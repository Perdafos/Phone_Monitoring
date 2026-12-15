//! Protokol: [Hello] sekali, lalu deretan [Frame]. Sama persis untuk kabel & nirkabel.
//! Hello : "PMN1" | width u16 | height u16 | fps u8        (9 byte, little-endian)
//! Frame : len u32 | pts_us u64 | payload H.264 Annex-B (1 access unit)
//! Beacon: "PMN1" | tcp_port u16   (UDP broadcast dari PC, untuk mode nirkabel)
use std::io::{self, Read, Write};

pub const MAGIC: &[u8; 4] = b"PMN1";
pub const TCP_PORT: u16 = 7000;
pub const BEACON_PORT: u16 = 7001;
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct Hello {
    pub width: u16, // 0 = tidak diketahui (ambil dari SPS)
    pub height: u16,
    pub fps: u8,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

pub fn write_hello(w: &mut impl Write, h: Hello) -> io::Result<()> {
    let mut b = [0u8; 9];
    b[..4].copy_from_slice(MAGIC);
    b[4..6].copy_from_slice(&h.width.to_le_bytes());
    b[6..8].copy_from_slice(&h.height.to_le_bytes());
    b[8] = h.fps;
    w.write_all(&b)
}

pub fn read_hello(r: &mut impl Read) -> io::Result<Hello> {
    let mut b = [0u8; 9];
    r.read_exact(&mut b)?;
    if b[..4] != MAGIC[..] {
        return Err(bad("magic salah"));
    }
    Ok(Hello {
        width: u16::from_le_bytes([b[4], b[5]]),
        height: u16::from_le_bytes([b[6], b[7]]),
        fps: b[8],
    })
}

/// Header + payload digabung jadi satu write (satu paket, tanpa tunda Nagle).
pub fn write_frame(w: &mut impl Write, pts_us: u64, au: &[u8]) -> io::Result<()> {
    let mut b = Vec::with_capacity(12 + au.len());
    b.extend_from_slice(&(au.len() as u32).to_le_bytes());
    b.extend_from_slice(&pts_us.to_le_bytes());
    b.extend_from_slice(au);
    w.write_all(&b)
}

/// Mengisi `buf` dengan satu frame, mengembalikan pts (mikrodetik).
pub fn read_frame(r: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<u64> {
    let mut h = [0u8; 12];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes(h[..4].try_into().unwrap()) as usize;
    let pts = u64::from_le_bytes(h[4..].try_into().unwrap());
    if len > MAX_FRAME {
        return Err(bad("frame terlalu besar"));
    }
    buf.resize(len, 0);
    r.read_exact(buf)?;
    Ok(pts)
}

pub fn beacon_msg() -> [u8; 6] {
    let mut m = [0u8; 6];
    m[..4].copy_from_slice(MAGIC);
    m[4..].copy_from_slice(&TCP_PORT.to_le_bytes());
    m
}

pub fn parse_beacon(d: &[u8]) -> Option<u16> {
    (d.len() == 6 && d[..4] == MAGIC[..]).then(|| u16::from_le_bytes([d[4], d[5]]))
}
