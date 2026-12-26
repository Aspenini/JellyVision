//! Landscapes for posters: a sky, a sun and a few ridges, different for every item.

fn hash(s: &str) -> u32 {
    s.bytes().fold(2_166_136_261, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619))
}

fn hue(h: f32, s: f32, l: f32) -> [f32; 3] {
    let channel = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

pub fn picture(id: &str, kind: &str, width: u32) -> Vec<u8> {
    let seed = hash(id);
    let r = |n: u32| ((seed ^ n.wrapping_mul(0x9E37_79B9)).wrapping_mul(0x85EB_CA6B) >> 12 & 1023) as f32 / 1023.0;
    let wide = kind == "Backdrop"
        || kind == "Thumb"
        || id.contains('e') && id.starts_with("series") && id.contains("s1e")
        || id.contains("s2e");
    let width = width.clamp(16, 1920);
    // Cameras are held either way. At full size a debug build would paint for seconds.
    let photo = id.strip_prefix("photo").and_then(|n| n.parse::<u32>().ok());
    let width = if photo.is_some() { width.min(1200) } else { width };
    let height = match photo {
        Some(n) if n % 4 != 2 => width * 2 / 3,
        _ if wide => width * 9 / 16,
        _ => width * 3 / 2,
    };
    let base = r(1);
    let (top, low) = (hue(base, 0.55, 0.13), hue((base + 0.08 + r(2) * 0.2) % 1.0, 0.7, 0.58));
    let sun = (0.2 + r(3) * 0.6, 0.25 + r(4) * 0.25, 0.05 + r(5) * 0.09);
    let aspect = width as f32 / height as f32;
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
            let mut c = mix(top, low, (v / 0.7).powf(1.4));
            let d = ((u - sun.0) * aspect).hypot(v - sun.1);
            c = mix(c, [1.0, 0.93, 0.8], (0.35 * (-d * 5.0).exp()) + ((sun.2 - d) * 300.0).clamp(0.0, 0.9));
            for ridge in 0..4u32 {
                let n = ridge as f32;
                let wave = |f: f32, p: f32| (u * aspect * f + p * 6.3).sin();
                let line = 0.5
                    + n * 0.12
                    + 0.05 * wave(3.0 + n, r(10 + ridge))
                    + 0.025 * wave(9.0 + n * 2.0, r(20 + ridge))
                    + 0.008 * wave(31.0, r(30 + ridge));
                if v > line {
                    c = mix(low, hue(base, 0.5, 0.05), 0.42 + n * 0.17);
                }
            }
            rgb.extend(c.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
        }
    }
    png(width, height, &rgb)
}

/// A hundred small pictures, each a plain colour that goes round the wheel, with a white bar as
/// long as the picture is far along its row.
pub fn sheet(sheet: u32) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(3200 * 1800 * 3);
    for row in 0..10 {
        // One line of each kind, repeated: pixel by pixel this takes seconds in a debug build.
        let line = |bar: bool| -> Vec<u8> {
            let one = |column: u32| {
                let color = hue(((sheet * 100 + row * 10 + column) * 37 % 100) as f32 / 100.0, 0.6, 0.4);
                let white = if bar { column as usize * 32 } else { 0 };
                let mut line = [255; 3].repeat(white);
                line.extend(color.map(|c| (c * 255.0) as u8).repeat(320 - white));
                line
            };
            (0..10).flat_map(one).collect()
        };
        rgb.extend(line(false).repeat(150));
        rgb.extend(line(true).repeat(30));
    }
    png(3200, 1800, &rgb)
}

fn png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::Fast);
    let written = encoder.write_header().and_then(|mut w| w.write_image_data(rgb));
    written.expect("writing to memory doesn't fail");
    out
}
