//! Books whose pages are pictures.

use crate::{Error, Files, broken};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::cmp::Ordering;

/// The longest side a page is drawn at, however far it is enlarged.
const LARGEST: f32 = 6000.0;

pub enum Page {
    /// A picture as it was in the file.
    Picture(Vec<u8>),
    /// Width, height, and four bytes for each pixel.
    Drawn(u32, u32, Vec<u8>),
}

pub struct Pages(Kind);

enum Kind {
    Comic(Files, Vec<String>),
    Pdf(Box<Pdf>),
}

impl Pages {
    pub(crate) fn comic(files: Files) -> Result<Self, Error> {
        let picture = |name: &&str| {
            let end = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
            let hidden = name.starts_with("__MACOSX") || name.rsplit('/').next().is_some_and(|n| n.starts_with('.'));
            !hidden && matches!(end.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "avif")
        };
        let mut names: Vec<String> = files.names().filter(picture).map(str::to_owned).collect();
        if names.is_empty() {
            return Err(broken("no pages"));
        }
        names.sort_by(|a, b| natural(a, b));
        Ok(Self(Kind::Comic(files, names)))
    }

    pub(crate) fn pdf(data: Vec<u8>) -> Result<Self, Error> {
        let pdf = Pdf::new(data).map_err(|e| {
            let why = format!("{e:?}");
            if why.contains("Decryption") || why.contains("Password") { Error::Locked } else { Error::Broken(why) }
        })?;
        if pdf.pages().is_empty() {
            return Err(broken("no pages"));
        }
        Ok(Self(Kind::Pdf(Box::new(pdf))))
    }

    pub fn count(&self) -> usize {
        match &self.0 {
            Kind::Comic(_, names) => names.len(),
            Kind::Pdf(pdf) => pdf.pages().len(),
        }
    }

    /// Whether a page can be had in any size, rather than in the one it was made in.
    pub fn is_drawn(&self) -> bool {
        matches!(self.0, Kind::Pdf(_))
    }

    /// Takes a moment for a drawn page, so not on the thread of a window.
    pub fn page(&self, n: usize, width: u32) -> Result<Page, Error> {
        match &self.0 {
            Kind::Comic(files, names) => {
                files.read(names.get(n).ok_or_else(|| broken("no such page"))?).map(Page::Picture)
            }
            Kind::Pdf(pdf) => {
                let page = pdf.pages().get(n).ok_or_else(|| broken("no such page"))?;
                let (w, h) = page.render_dimensions();
                let (w, h) = (w.max(1.0), h.max(1.0));
                let scale = (width.max(1) as f32 / w).min(LARGEST / w.max(h));
                let size = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
                let (cache, how) = (RenderCache::new(), RenderSettings::default());
                let drawn = hayro::render(page, &cache, &InterpreterSettings::default(), &how, &size);
                let (w, h) = (drawn.width().into(), drawn.height().into());
                Ok(Page::Drawn(w, h, drawn.data_as_u8_slice().to_vec()))
            }
        }
    }
}

/// Page 10 comes after page 9.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (x, y) = (digits(a), digits(b));
        if x > 0 && y > 0 {
            let (m, n) = (a[..x].trim_start_matches('0'), b[..y].trim_start_matches('0'));
            match m.len().cmp(&n.len()).then_with(|| m.cmp(n)) {
                Ordering::Equal => (a, b) = (&a[x..], &b[y..]),
                other => return other,
            }
            continue;
        }
        let (mut p, mut q) = (a.chars(), b.chars());
        match (p.next(), q.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) => match x.to_lowercase().cmp(y.to_lowercase()) {
                Ordering::Equal => (a, b) = (p.as_str(), q.as_str()),
                other => return other,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Book, open, tests::archive};

    fn pages(data: Vec<u8>) -> Pages {
        match open(data) {
            Ok(Book::Pages(pages)) => pages,
            Ok(_) => panic!("it isn't text"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_comics_pages_come_in_the_order_people_count() {
        let p = pages(archive(&[
            ("c/page10.jpg", b"10"),
            ("c/Page 9.JPG", b"9"),
            ("c/page2.jpg", b"2"),
            ("c/page010b.png", b"10b"),
            ("__MACOSX/c/._page2.jpg", b"no"),
            ("ComicInfo.xml", b"no"),
        ]));
        let read = |n| match p.page(n, 100) {
            Ok(Page::Picture(data)) => String::from_utf8(data).unwrap(),
            _ => "?".into(),
        };
        assert_eq!((p.count(), p.is_drawn()), (4, false));
        assert_eq!([0, 1, 2, 3].map(read), ["9", "2", "10", "10b"]);
        assert!(p.page(4, 100).is_err());
        assert_eq!(natural("a7", "a07"), Ordering::Equal);
        assert_eq!(natural("a99999999999999999999999", "a100000000000000000000000"), Ordering::Less);
    }

    /// One page of 200 by 100 with a red half.
    #[test]
    fn a_pdf_is_drawn_at_the_size_asked_for() {
        let draw = "1 0 0 rg 0 0 100 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()),
        ];
        let (mut out, mut places) = (String::from("%PDF-1.4\n"), Vec::new());
        for (n, object) in objects.iter().enumerate() {
            places.push(out.len());
            out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
        }
        let start = out.len();
        out += "xref\n0 5\n0000000000 65535 f \n";
        places.iter().for_each(|p| out += &format!("{p:010} 00000 n \n"));
        out += &format!("trailer << /Size 5 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF");
        let p = pages(out.into_bytes());
        assert_eq!((p.count(), p.is_drawn()), (1, true));
        let Ok(Page::Drawn(w, h, data)) = p.page(0, 400) else { panic!("no page") };
        assert_eq!((w, h, data.len()), (400, 200, 400 * 200 * 4));
        let at = |x: usize, y: usize| &data[(y * 400 + x) * 4..][..4];
        assert_eq!((at(50, 100), at(350, 100)), (&[255, 0, 0, 255][..], &[255; 4][..]));
        let Ok(Page::Drawn(w, ..)) = p.page(0, 100_000) else { panic!("no page") };
        assert_eq!(w, 6000, "there is a limit");
    }
}
