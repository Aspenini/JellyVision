#![forbid(unsafe_code)]
//! Books as the files they come in: text to lay out (EPUB), and pages that are pictures (comics, PDF).

mod epub;
mod html;
mod pages;

pub use epub::{Chapter, Contents, Epub};
pub use html::{Block, Mark, Text};
pub use pages::{Page, Pages};

use std::io::{Cursor, Read};
use std::sync::Arc;
use zip::ZipArchive;

/// Nothing in a real book is larger, and a small file can claim to hold anything.
const MOST: u64 = 128 << 20;

pub enum Book {
    Text(Epub),
    Pages(Pages),
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if matches!(self, Self::Text(_)) { "Text(..)" } else { "Pages(..)" })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A kind of file this can't read, by its usual name.
    Unknown(&'static str),
    /// Copy protection.
    Locked,
    Broken(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown("") => f.write_str("files of this kind can't be read"),
            Self::Unknown(kind) => write!(f, "{kind} files can't be read"),
            Self::Locked => write!(f, "the book is copy-protected"),
            Self::Broken(why) => write!(f, "the file is damaged: {why}"),
        }
    }
}

impl std::error::Error for Error {}

fn broken(why: impl ToString) -> Error {
    Error::Broken(why.to_string())
}

/// By what is in the file: servers don't say, and names lie.
pub fn open(data: Vec<u8>) -> Result<Book, Error> {
    // A PDF may have some bytes of something else in front.
    let head = &data[..data.len().min(1024)];
    if head.windows(5).any(|w| w == b"%PDF-") {
        return Ok(Book::Pages(Pages::pdf(data)?));
    }
    if data.get(60..68) == Some(b"BOOKMOBI") {
        return Err(Error::Unknown("MOBI"));
    }
    if data.starts_with(b"Rar!") {
        return Err(Error::Unknown("CBR"));
    }
    if data.starts_with(b"7z\xBC\xAF") {
        return Err(Error::Unknown("CB7"));
    }
    if !data.starts_with(b"PK") {
        return Err(Error::Unknown(""));
    }
    let files = Files::new(data)?;
    if files.has("META-INF/container.xml") {
        return Ok(Book::Text(Epub::new(files)?));
    }
    Ok(Book::Pages(Pages::comic(files)?))
}

/// The files in a book that is an archive.
#[derive(Clone)]
struct Files {
    archive: ZipArchive<Cursor<Arc<[u8]>>>,
    names: Arc<[String]>,
}

impl Files {
    fn new(data: Vec<u8>) -> Result<Self, Error> {
        let archive = ZipArchive::new(Cursor::new(data.into())).map_err(broken)?;
        let names = archive.file_names().flatten().map(|n| n.into_owned()).collect();
        Ok(Self { archive, names })
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    fn has(&self, name: &str) -> bool {
        self.names().any(|n| n == name)
    }

    /// Links in books often have the wrong case.
    fn find(&self, name: &str) -> Option<String> {
        let loose = || self.names().find(|n| n.eq_ignore_ascii_case(name)).map(str::to_owned);
        if self.has(name) { Some(name.to_owned()) } else { loose() }
    }

    fn size(&self, name: &str) -> u64 {
        self.archive.clone().by_name(name).map_or(0, |f| f.size())
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        let name = self.find(name).ok_or_else(|| broken(format!("{name} is missing")))?;
        // Copies share the data and its index.
        let mut archive = self.archive.clone();
        let file = archive.by_name(&name).map_err(broken)?;
        let mut out = Vec::new();
        file.take(MOST).read_to_end(&mut out).map_err(broken)?;
        Ok(out)
    }

    fn text(&self, name: &str) -> Result<String, Error> {
        let bytes = self.read(name)?;
        let wide = |of: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| of(*c)).collect();
            String::from_utf16_lossy(&units)
        };
        Ok(match bytes.as_slice() {
            [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
            [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
            [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
            _ => String::from_utf8_lossy(&bytes).into_owned(),
        })
    }
}

/// `link` as seen from the file `base`: the file it means, and the place in it.
fn resolve(base: &str, link: &str) -> (String, Option<String>) {
    let (path, place) = match link.split_once('#') {
        Some((path, place)) => (path, Some(place.to_owned())),
        None => (link, None),
    };
    if path.is_empty() {
        return (base.to_owned(), place);
    }
    let mut parts: Vec<&str> = if path.starts_with('/') { Vec::new() } else { base.split('/').collect() };
    parts.pop();
    let path = unescape(path);
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    (parts.join("/"), place)
}

/// `%20` and its kind.
fn unescape(path: &str) -> String {
    let bytes = path.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn links_lead_to_files() {
        assert_eq!(resolve("OEBPS/text/one.xhtml", "../img/a%20b.png"), ("OEBPS/img/a b.png".into(), None));
        assert_eq!(resolve("toc.ncx", "text/one.xhtml#p2"), ("text/one.xhtml".into(), Some("p2".into())));
        assert_eq!(resolve("a/b.xhtml", "#here"), ("a/b.xhtml".into(), Some("here".into())));
        assert_eq!(resolve("a.xhtml", "../../b.png").0, "b.png");
        assert_eq!(unescape("50%"), "50%");
    }

    #[test]
    fn other_kinds_of_files_are_named() {
        let error = |data: &[u8]| open(data.to_vec()).err().unwrap();
        assert_eq!(error(b"Rar!\x1a\x07"), Error::Unknown("CBR"));
        assert_eq!(error(b"7z\xBC\xAF\x27\x1C"), Error::Unknown("CB7"));
        assert_eq!(error(&[&[0; 60], &b"BOOKMOBI"[..]].concat()), Error::Unknown("MOBI"));
        assert_eq!(error(b"hello"), Error::Unknown(""));
        assert!(matches!(error(b"PK\x03\x04 not really"), Error::Broken(_)));
        assert!(matches!(error(b"%PDF-1.4 not really"), Error::Broken(_)));
    }
}
