//! Phone Monitor — pengirim layar (PC).
//! Klik dua kali = jalan: mencari/mengunduh ffmpeg & adb sendiri, memilih encoder GPU otomatis,
//! kabel (USB) dan Wi-Fi aktif bersamaan. Capture+encode dikerjakan ffmpeg; Rust memotong
//! stream per-frame dan mengirimnya dengan latensi minimum. Tanpa dependensi eksternal.
use proto::{Hello, BEACON_PORT, TCP_PORT};
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Auto,
    Wired,
    Wireless,
}

struct Cfg {
    mode: Mode,
    fps: u32,
    mbps: u32,
    encoder: String,
    size: Option<(u16, u16)>,
    display: u32,
    ffmpeg: PathBuf,
}

/// Bila encoder hardware gagal total, sesi berikutnya otomatis memakai libx264.
static FALLBACK: AtomicBool = AtomicBool::new(false);

fn other(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Other, m.to_string())
}

fn parse() -> (Cfg, bool) {
    let mut c = Cfg {
        mode: Mode::Auto,
        fps: 60,
        mbps: 15,
        encoder: "auto".into(),
        size: None,
        display: 0,
        ffmpeg: PathBuf::new(),
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let interactive = args.is_empty();
    let mut it = args.into_iter();
    while let Some(k) = it.next() {
        let v = it.next().unwrap_or_default();
        match k.as_str() {
            "--mode" => {
                c.mode = match v.as_str() {
                    "wired" => Mode::Wired,
                    "wireless" => Mode::Wireless,
                    _ => Mode::Auto,
                }
            }
            "--fps" => c.fps = v.parse().unwrap_or(60).max(1),
            "--mbps" => c.mbps = v.parse().unwrap_or(15).max(1),
            "--encoder" => c.encoder = v,
            "--display" => c.display = v.parse().unwrap_or(0),
            "--size" => c.size = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))),
            _ => eprintln!("flag tidak dikenal: {k}"),
        }
    }
    (c, interactive)
}

fn ask_mode() -> Mode {
    eprintln!("=== Phone Monitor ===");
    eprintln!("  [1] Otomatis: kabel USB + Wi-Fi sekaligus (default)");
    eprintln!("  [2] Kabel USB saja (paling aman & paling rendah delay)");
    eprintln!("  [3] Wi-Fi saja");
    eprint!("Pilih (Enter = 1): ");
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    match s.trim() {
        "2" => Mode::Wired,
        "3" => Mode::Wireless,
        _ => Mode::Auto,
    }
}

// ---------- mencari / mengunduh ffmpeg & adb ----------

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn tools_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("PhoneMonitor")
        .join("bin")
}

fn works(p: &Path, arg: &str) -> bool {
    Command::new(p)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Urutan cari: di samping .exe, di folder tools, lalu PATH.
fn locate(rel: &str, arg: &str) -> Option<PathBuf> {
    let file = Path::new(rel).file_name()?.to_owned();
    let mut c = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        c.push(d.join(&file));
    }
    c.push(tools_dir().join(rel));
    c.push(PathBuf::from(&file));
    c.into_iter().find(|p| works(p, arg))
}

/// Unduh zip dengan curl.exe & ekstrak anggota tertentu dengan tar (keduanya bawaan Windows 10/11).
#[cfg(windows)]
fn fetch(url: &str, members: &[&str], dest: &Path) -> bool {
    let _ = std::fs::create_dir_all(dest);
    let zip = dest.join("_dl.zip");
    let ok = Command::new("curl.exe").args(["-L", "--fail", "-o"]).arg(&zip).arg(url).status().map(|s| s.success()).unwrap_or(false)
        && Command::new("tar").arg("-xf").arg(&zip).arg("-C").arg(dest).args(members).status().map(|s| s.success()).unwrap_or(false);
    let _ = std::fs::remove_file(&zip);
    ok
}

#[cfg(not(windows))]
fn fetch(_: &str, _: &[&str], _: &Path) -> bool {
    false
}

fn get_ffmpeg() -> Option<PathBuf> {
    if let Some(p) = locate(&exe("ffmpeg"), "-version") {
        return Some(p);
    }
    eprintln!("ffmpeg belum ada -> mengunduh (sekali saja, +-90 MB)...");
    let d = tools_dir();
    let inner = "ffmpeg-master-latest-win64-gpl";
    let url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
    if fetch(url, &[&format!("{inner}/bin/ffmpeg.exe")], &d) {
        let _ = std::fs::rename(d.join(inner).join("bin").join("ffmpeg.exe"), d.join("ffmpeg.exe"));
        let _ = std::fs::remove_dir_all(d.join(inner));
    }
    locate(&exe("ffmpeg"), "-version")
}

fn get_adb() -> Option<PathBuf> {
    let rel = format!("platform-tools/{}", exe("adb"));
    if let Some(p) = locate(&rel, "version") {
        return Some(p);
    }
    eprintln!("adb belum ada -> mengunduh platform-tools (sekali saja)...");
    fetch(
        "https://dl.google.com/android/repository/platform-tools-latest-windows.zip",
        &["platform-tools/adb.exe", "platform-tools/AdbWinApi.dll", "platform-tools/AdbWinUsbApi.dll"],
        &tools_dir(),
    );
    locate(&rel, "version")
}

/// Mencoba encode 2 frame dengan tiap encoder GPU; yang berhasil dipakai.
fn pick_encoder(ff: &Path) -> String {
    for e in ["h264_nvenc", "h264_amf", "h264_qsv"] {
        let ok = Command::new(ff)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=black:s=640x360:r=30"])
            .args(["-frames:v", "2", "-c:v", e, "-f", "null", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return e.into();
        }
    }
    "libx264".into()
}

// ---------- ffmpeg & pemecah frame ----------

fn add(a: &mut Vec<String>, xs: &[&str]) {
    a.extend(xs.iter().map(|x| x.to_string()));
}

fn encoder_of(c: &Cfg) -> &str {
    if FALLBACK.load(Ordering::Relaxed) {
        "libx264"
    } else {
        &c.encoder
    }
}

fn ffmpeg_args(c: &Cfg) -> Vec<String> {
    let enc = encoder_of(c);
    let mut a = Vec::new();
    add(&mut a, &["-hide_banner", "-loglevel", "error"]);
    let fps = c.fps.to_string();

    if cfg!(windows) {
        // DXGI Desktop Duplication: frame tetap di GPU.
        add(&mut a, &["-f", "lavfi", "-i", &format!("ddagrab=output_idx={}:framerate={}", c.display, c.fps)]);
    } else {
        let d = std::env::var("DISPLAY").unwrap_or_else(|_| ":0.0".into());
        add(&mut a, &["-f", "x11grab", "-framerate", &fps, "-i", &d]);
    }

    // Jalur GPU langsung (tanpa copy ke CPU) hanya untuk NVENC/AMF tanpa scaling.
    let gpu_direct = cfg!(windows) && matches!(enc, "h264_nvenc" | "h264_amf") && c.size.is_none();
    if !gpu_direct {
        let hw = if cfg!(windows) { "hwdownload,format=bgra," } else { "" };
        let scale = c.size.map(|(w, h)| format!("scale={w}:{h}:flags=fast_bilinear,")).unwrap_or_default();
        add(&mut a, &["-vf", &format!("{hw}{scale}format=yuv420p")]);
    }

    add(&mut a, &["-c:v", enc]);
    match enc {
        "h264_nvenc" => add(&mut a, &["-preset", "p1", "-tune", "ll", "-rc", "cbr", "-zerolatency", "1"]),
        "h264_qsv" => add(&mut a, &["-preset", "veryfast", "-look_ahead", "0"]),
        "h264_amf" => add(&mut a, &["-usage", "ultralowlatency", "-quality", "speed"]),
        _ => add(&mut a, &["-preset", "ultrafast", "-tune", "zerolatency"]),
    }
    let rate = format!("{}M", c.mbps);
    let bufsize = format!("{}k", (c.mbps * 1000 / c.fps).max(1)); // ~1 frame: buffer rate-control kecil
    add(
        &mut a,
        &[
            "-bf", "0", "-g", &fps, "-b:v", &rate, "-maxrate", &rate, "-bufsize", &bufsize,
            "-bsf:v", "h264_metadata=aud=insert", // penanda batas frame (AUD)
            "-flush_packets", "1", "-f", "h264", "pipe:1",
        ],
    );
    a
}

/// Mencari awal AUD (NAL tipe 9) berikutnya mulai dari `from`.
fn find_aud(b: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 3 < b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 && (b[i + 3] & 0x1f) == 9 {
            return Some(if i > 0 && b[i - 1] == 0 { i - 1 } else { i });
        }
        i += 1;
    }
    None
}

fn is_key(au: &[u8]) -> bool {
    au.windows(4).any(|w| w[0] == 0 && w[1] == 0 && w[2] == 1 && (w[3] & 0x1f) == 5)
}

#[derive(Default)]
struct Splitter {
    buf: Vec<u8>,
}

impl Splitter {
    fn push(&mut self, data: &[u8], mut emit: impl FnMut(&[u8])) {
        self.buf.extend_from_slice(data);
        while let Some(end) = find_aud(&self.buf, 4) {
            emit(&self.buf[..end]);
            self.buf.drain(..end);
        }
    }
}

fn serve(mut sock: TcpStream, c: &Cfg) -> io::Result<()> {
    sock.set_nodelay(true)?;
    let (width, height) = c.size.unwrap_or((0, 0));
    proto::write_hello(&mut sock, Hello { width, height, fps: c.fps as u8 })?;

    // ffmpeg hanya jalan selama ada HP yang terhubung -> hemat CPU/GPU.
    let mut ff = Command::new(&c.ffmpeg).args(ffmpeg_args(c)).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
    let mut out = ff.stdout.take().unwrap();

    let (tx, rx) = sync_channel::<(u64, Vec<u8>)>(2);
    let start = Instant::now();
    thread::spawn(move || {
        let mut sp = Splitter::default();
        let mut chunk = vec![0u8; 128 * 1024];
        let mut need_key = true; // mulai (dan pulih dari frame terbuang) hanya di keyframe
        loop {
            let n = match out.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            let mut gone = false;
            sp.push(&chunk[..n], |au| {
                let key = is_key(au);
                if need_key && !key {
                    return;
                }
                match tx.try_send((start.elapsed().as_micros() as u64, au.to_vec())) {
                    Ok(()) => {
                        if key {
                            need_key = false
                        }
                    }
                    // Jaringan tertinggal: BUANG frame, jangan antre -> latensi tidak menumpuk.
                    Err(TrySendError::Full(_)) => need_key = true,
                    Err(TrySendError::Disconnected(_)) => gone = true,
                }
            });
            if gone {
                return;
            }
        }
    });

    let mut sent = 0u32;
    let res = rx.iter().try_for_each(|(pts, au)| {
        sent += 1;
        proto::write_frame(&mut sock, pts, &au)
    });
    let _ = ff.kill();
    let _ = ff.wait();
    if res.is_ok() && sent == 0 && !FALLBACK.swap(true, Ordering::Relaxed) {
        eprintln!("Encoder GPU gagal -> beralih ke software (libx264), HP akan tersambung ulang otomatis.");
    }
    res
}

// ---------- penemuan & kabel ----------

fn primary_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?; // tidak mengirim paket; hanya memilih antarmuka utama
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v) => Some(v),
        _ => None,
    }
}

fn beacon_loop() {
    let Ok(s) = UdpSocket::bind("0.0.0.0:0") else { return };
    let _ = s.set_broadcast(true);
    let msg = proto::beacon_msg();
    loop {
        let _ = s.send_to(&msg, ("255.255.255.255", BEACON_PORT));
        if let Some(ip) = primary_ip() {
            let o = ip.octets();
            let _ = s.send_to(&msg, (Ipv4Addr::new(o[0], o[1], o[2], 255), BEACON_PORT));
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn adb_reverse_loop(adb: PathBuf) {
    let p = format!("tcp:{TCP_PORT}");
    loop {
        let _ = Command::new(&adb)
            .args(["reverse", p.as_str(), p.as_str()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        thread::sleep(Duration::from_secs(3)); // otomatis pulih saat kabel dicabut-colok
    }
}

fn pause() {
    eprint!("\nTekan Enter untuk menutup...");
    let _ = io::stdin().read_line(&mut String::new());
}

fn main() {
    if let Err(e) = run() {
        eprintln!("\nGAGAL: {e}");
        pause();
        std::process::exit(1);
    }
}

fn run() -> io::Result<()> {
    let (mut c, interactive) = parse();
    if interactive {
        c.mode = ask_mode();
    }
    c.ffmpeg = get_ffmpeg().ok_or_else(|| other("ffmpeg tidak ditemukan dan gagal diunduh. Pasang ffmpeg lalu coba lagi."))?;
    if c.encoder == "auto" {
        eprintln!("Mencari encoder GPU...");
        c.encoder = pick_encoder(&c.ffmpeg);
    }
    eprintln!("Encoder: {}", c.encoder);

    let use_usb = c.mode != Mode::Wireless;
    let use_wifi = c.mode != Mode::Wired;
    let adb = if use_usb { get_adb() } else { None };
    if use_usb && adb.is_none() {
        if c.mode == Mode::Wired {
            return Err(other("adb tidak ditemukan dan gagal diunduh."));
        }
        eprintln!("Peringatan: adb tidak ada -> mode kabel dimatikan, Wi-Fi tetap jalan.");
    }

    // Hanya-kabel: dengarkan localhost saja (tidak terbuka ke jaringan).
    let bind = if use_wifi { "0.0.0.0" } else { "127.0.0.1" };
    let listener = TcpListener::bind((bind, TCP_PORT))?;

    if let Some(a) = adb {
        thread::spawn(move || adb_reverse_loop(a));
        eprintln!("Kabel : colok USB, aktifkan USB debugging, lalu izinkan komputer ini di layar HP.");
    }
    if use_wifi {
        thread::spawn(beacon_loop);
        if let Some(ip) = primary_ip() {
            eprintln!("Wi-Fi : IP PC {ip}. HP dan PC harus satu jaringan (disarankan 5 GHz).");
        }
        eprintln!("        (Izinkan Windows Firewall bila diminta. Jaringan tidak terenkripsi: pakai di jaringan tepercaya.)");
    }
    eprintln!("\nSiap. Buka aplikasi Phone Monitor di HP. Tutup jendela ini untuk berhenti.");

    for s in listener.incoming() {
        match s {
            Ok(s) => {
                eprintln!("HP terhubung: {:?}", s.peer_addr());
                let r = serve(s, &c);
                eprintln!("sesi selesai: {}", r.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string()));
            }
            Err(e) => eprintln!("accept gagal: {e}"),
        }
    }
    Ok(())
}
