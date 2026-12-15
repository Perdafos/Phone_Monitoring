//! Penerima (HP Android). Zero-copy: H.264 -> MediaCodec (hardware) -> langsung ke Surface.
//! Tidak ada OpenGL, tidak ada salinan piksel, tidak ada Java.
use android_activity::{AndroidApp, MainEvent, PollEvent, WindowManagerFlags};
use ndk::media::media_codec::{
    DequeuedInputBufferResult, DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection, MediaFormat,
};
use ndk::native_window::NativeWindow;
use std::io;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn ioerr(e: impl std::fmt::Debug) -> io::Error {
    io::Error::new(io::ErrorKind::Other, format!("{e:?}"))
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info));
    app.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());

    let mut worker: Option<(Arc<AtomicBool>, JoinHandle<()>)> = None;
    let mut quit = false;
    while !quit {
        app.poll_events(Some(Duration::from_millis(500)), |ev| {
            let PollEvent::Main(ev) = ev else { return };
            match ev {
                MainEvent::InitWindow { .. } => {
                    if worker.is_none() {
                        if let Some(win) = app.native_window() {
                            let stop = Arc::new(AtomicBool::new(false));
                            let s = stop.clone();
                            worker = Some((stop, thread::spawn(move || run(win, s))));
                        }
                    }
                }
                MainEvent::TerminateWindow { .. } | MainEvent::Destroy => {
                    // Surface tidak boleh dipakai setelah ini -> hentikan & tunggu worker.
                    if let Some((stop, h)) = worker.take() {
                        stop.store(true, Ordering::Relaxed);
                        let _ = h.join();
                    }
                    if matches!(ev, MainEvent::Destroy) {
                        quit = true;
                    }
                }
                _ => {}
            }
        });
    }
}

fn run(win: NativeWindow, stop: Arc<AtomicBool>) {
    let beacon = UdpSocket::bind(("0.0.0.0", proto::BEACON_PORT)).ok();
    if let Some(b) = &beacon {
        let _ = b.set_read_timeout(Some(Duration::from_millis(700)));
    }
    while !stop.load(Ordering::Relaxed) {
        if let Some(s) = connect(beacon.as_ref()) {
            if let Err(e) = play(s, &win, &stop) {
                log::warn!("sesi berhenti: {e}");
            }
        } else if beacon.is_none() {
            thread::sleep(Duration::from_millis(300));
        }
    }
}

/// Urutan: (1) KABEL via `adb reverse` -> localhost, (2) NIRKABEL via beacon UDP dari PC.
fn connect(beacon: Option<&UdpSocket>) -> Option<TcpStream> {
    let usb: SocketAddr = ([127, 0, 0, 1], proto::TCP_PORT).into();
    if let Ok(s) = TcpStream::connect_timeout(&usb, Duration::from_millis(200)) {
        return Some(s);
    }
    let mut buf = [0u8; 16];
    let (n, from) = beacon?.recv_from(&mut buf).ok()?;
    let port = proto::parse_beacon(&buf[..n])?;
    TcpStream::connect_timeout(&SocketAddr::new(from.ip(), port), Duration::from_secs(1)).ok()
}

fn play(mut sock: TcpStream, win: &NativeWindow, stop: &AtomicBool) -> io::Result<()> {
    sock.set_nodelay(true)?;
    sock.set_read_timeout(Some(Duration::from_secs(1)))?;
    let hello = proto::read_hello(&mut sock)?;
    let (w, h) = if hello.width == 0 { (1920, 1080) } else { (hello.width as i32, hello.height as i32) };

    let codec = MediaCodec::from_decoder_type("video/avc").ok_or_else(|| ioerr("decoder H.264 tidak ada"))?;
    let mut fmt = MediaFormat::new();
    fmt.set_str("mime", "video/avc");
    fmt.set_i32("width", w);
    fmt.set_i32("height", h);
    fmt.set_i32("max-width", 3840); // izinkan resolusi berubah mengikuti SPS
    fmt.set_i32("max-height", 2160);
    fmt.set_i32("low-latency", 1); // Android 11+
    fmt.set_i32("priority", 0); // realtime
    codec.configure(&fmt, Some(win), MediaCodecDirection::Decoder).map_err(ioerr)?;
    codec.start().map_err(ioerr)?;

    let r = decode_loop(&codec, &mut sock, stop);
    let _ = codec.stop();
    r
}

fn decode_loop(codec: &MediaCodec, sock: &mut TcpStream, stop: &AtomicBool) -> io::Result<()> {
    let mut au = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let pts = proto::read_frame(sock, &mut au)?;
        loop {
            match codec.dequeue_input_buffer(Duration::from_millis(5)).map_err(ioerr)? {
                DequeuedInputBufferResult::Buffer(mut input) => {
                    let dst = input.buffer_mut();
                    if au.len() > dst.len() {
                        return Err(ioerr("frame lebih besar dari input buffer"));
                    }
                    for (d, s) in dst.iter_mut().zip(&au) {
                        d.write(*s);
                    }
                    codec.queue_input_buffer(input, 0, au.len(), pts, 0).map_err(ioerr)?;
                    break;
                }
                DequeuedInputBufferResult::TryAgainLater => {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    render_ready(codec, Duration::ZERO)?;
                }
            }
        }
        render_ready(codec, Duration::from_millis(8))?;
    }
    Ok(())
}

/// Menampilkan semua frame yang sudah siap. `true` = render ke Surface sekarang juga.
fn render_ready(codec: &MediaCodec, mut wait: Duration) -> io::Result<()> {
    loop {
        match codec.dequeue_output_buffer(wait).map_err(ioerr)? {
            DequeuedOutputBufferInfoResult::Buffer(out) => {
                codec.release_output_buffer(out, true).map_err(ioerr)?;
                wait = Duration::ZERO;
            }
            DequeuedOutputBufferInfoResult::TryAgainLater => return Ok(()),
            _ => {}
        }
    }
}
