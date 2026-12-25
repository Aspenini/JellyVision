//! Moving colour of any length as uncompressed YUV4MPEG. Any byte of it can be worked out
//! alone, so seeking works without the file ever existing.

use std::io::Write;
use std::net::TcpStream;

const W: usize = 320;
const H: usize = 180;
const HEAD: &[u8] = b"YUV4MPEG2 W320 H180 F24:1 Ip A1:1 C420mpeg2\n";
const FRAME: &[u8] = b"FRAME\n";
const FRAME_SIZE: usize = FRAME.len() + W * H * 3 / 2;

fn frame(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_SIZE);
    out.extend_from_slice(FRAME);
    let bar = n * 2 % W;
    for y in 0..H {
        for x in 0..W {
            let near = x.abs_diff(bar).min(255) as u8;
            out.push(40 + (y / 3) as u8 + (120u8.saturating_sub(near.saturating_mul(4))));
        }
    }
    for plane in [0, 60] {
        for _ in 0..H / 2 {
            out.extend((0..W / 2).map(|x| (90 + plane + (x / 4 + n / 12) % 60) as u8));
        }
    }
    out
}

pub fn serve(stream: &mut TcpStream, seconds: usize, range: Option<&str>) -> std::io::Result<()> {
    let frames = 24 * seconds;
    let total = HEAD.len() + frames * FRAME_SIZE;
    let start = range
        .and_then(|r| r.strip_prefix("bytes=")?.split('-').next()?.parse::<usize>().ok())
        .filter(|s| *s < total)
        .unwrap_or(0);
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: video/x-yuv4mpeg\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n\
         Content-Range: bytes {start}-{}/{total}\r\nConnection: close\r\n\r\n",
        total - start,
        total - 1,
    )?;
    let mut at = start;
    if at < HEAD.len() {
        stream.write_all(&HEAD[at..])?;
        at = HEAD.len();
    }
    let (first, mut skip) = ((at - HEAD.len()) / FRAME_SIZE, (at - HEAD.len()) % FRAME_SIZE);
    for n in first..frames {
        stream.write_all(&frame(n)[skip..])?;
        skip = 0;
    }
    Ok(())
}

/// Three minutes of a quiet, slowly beating chord, as a WAV file.
pub fn song(stream: &mut TcpStream, range: Option<&str>) -> std::io::Result<()> {
    const RATE: usize = 8000;
    const SAMPLES: usize = RATE * 180;
    let total = 44 + SAMPLES * 2;
    let mut head = Vec::from(*b"RIFF");
    head.extend((total as u32 - 8).to_le_bytes());
    head.extend(b"WAVEfmt ");
    head.extend(16u32.to_le_bytes());
    head.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
    head.extend([RATE as u32, RATE as u32 * 2].into_iter().flat_map(u32::to_le_bytes));
    head.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
    head.extend(b"data");
    head.extend((SAMPLES as u32 * 2).to_le_bytes());
    let start = range
        .and_then(|r| r.strip_prefix("bytes=")?.split('-').next()?.parse::<usize>().ok())
        .filter(|s| *s < total)
        .unwrap_or(0);
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n\
         Content-Range: bytes {start}-{}/{total}\r\nConnection: close\r\n\r\n",
        total - start,
        total - 1,
    )?;
    let body = (0..SAMPLES).flat_map(|n| {
        let t = n as f32 / RATE as f32 * std::f32::consts::TAU;
        let tone = (t * 220.0).sin() + (t * 277.4).sin() + (t * 330.0).sin();
        ((tone * 900.0) as i16).to_le_bytes()
    });
    let bytes: Vec<u8> = head.into_iter().chain(body).skip(start).collect();
    stream.write_all(&bytes)
}
