//! EPUB: a small web site in an archive, with a list of what comes after what.

use crate::html::{self, Block, attribute, local};
use crate::{Error, Files, broken, resolve};
use quick_xml::events::Event;
use std::collections::HashMap;
use std::ops::Range;

/// A file with more than this is shown in pieces, or laying it out would take a while.
const LONG: u64 = 200_000;
const PIECE: usize = 250;

/// A line of the table of contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    pub title: String,
    /// How far in: parts are at 0, the chapters in them at 1.
    pub depth: u8,
    /// Where it leads, as a chapter and one of its blocks.
    pub chapter: usize,
    pub block: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chapter {
    pub blocks: Vec<Block>,
}

struct Piece {
    file: String,
    /// Of a long file, the blocks.
    range: Option<Range<usize>>,
    /// How much of the book it is, in no particular unit.
    weight: u64,
}

pub struct Epub {
    files: Files,
    pub title: String,
    pub contents: Vec<Contents>,
    pieces: Vec<Piece>,
}

struct Entry {
    href: String,
    kind: String,
    properties: String,
}

impl Epub {
    pub(crate) fn new(files: Files) -> Result<Self, Error> {
        // Fonts may be scrambled without the text being locked.
        if let Ok(list) = files.text("META-INF/encryption.xml")
            && links(&list, "CipherReference", "URI").iter().any(|u| {
                let u = u.to_ascii_lowercase();
                u.ends_with(".xhtml") || u.ends_with(".html") || u.ends_with(".htm")
            })
        {
            return Err(Error::Locked);
        }
        let container = files.text("META-INF/container.xml")?;
        let package = links(&container, "rootfile", "full-path").into_iter().next();
        let package = package.ok_or_else(|| broken("no list of contents"))?;
        let text = files.text(&package)?;

        let (mut entries, mut spine, mut ncx) = (HashMap::new(), Vec::new(), None);
        let (mut title, mut in_title) = (String::new(), false);
        let mut reader = html::reader(&text);
        loop {
            match reader.read_event() {
                Ok(Event::Start(e) | Event::Empty(e)) => match local(e.name().as_ref()) {
                    "item" => {
                        if let (Some(id), Some(href)) = (attribute(&e, "id"), attribute(&e, "href")) {
                            let href = resolve(&package, &href).0;
                            let kind = attribute(&e, "media-type").unwrap_or_default();
                            let properties = attribute(&e, "properties").unwrap_or_default();
                            entries.insert(id, Entry { href, kind, properties });
                        }
                    }
                    "spine" => ncx = attribute(&e, "toc"),
                    "itemref" => spine.extend(attribute(&e, "idref")),
                    "title" => in_title = title.is_empty(),
                    _ => {}
                },
                Ok(Event::Text(t)) if in_title => title.push_str(&t),
                Ok(Event::GeneralRef(e)) if in_title => title.push_str(&html::entity(&e)),
                Ok(Event::End(_)) => in_title = false,
                Ok(Event::Eof) | Err(_) => break,
                Ok(_) => {}
            }
        }

        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut pieces = Vec::new();
        for file in spine.iter().filter_map(|id| entries.get(id)).filter_map(|e| files.find(&e.href)) {
            let weight = files.size(&file).max(1);
            if weight <= LONG {
                pieces.push(Piece { file, range: None, weight });
                continue;
            }
            let count = html::parse(&file, &files.text(&file)?).0.len();
            let parts = count.div_ceil(PIECE).max(1);
            pieces.extend((0..parts).map(|n| Piece {
                file: file.clone(),
                range: Some(n * PIECE..((n + 1) * PIECE).min(count)),
                weight: (weight / parts as u64).max(1),
            }));
        }
        if pieces.is_empty() {
            return Err(broken("no text"));
        }

        let nav = entries.values().find(|e| e.properties.split_whitespace().any(|p| p == "nav"));
        let ncx = ncx.and_then(|id| entries.get(&id)).or(entries.values().find(|e| e.kind.contains("dtbncx")));
        let mut lines = Vec::new();
        if let Some(text) = nav.and_then(|e| files.text(&e.href).ok()) {
            lines = nav_lines(&nav.expect("just used").href, &text);
        }
        if lines.is_empty()
            && let Some(e) = ncx
        {
            lines = files.text(&e.href).map(|text| ncx_lines(&e.href, &text)).unwrap_or_default();
        }
        let mut out = Self { files, title, contents: Vec::new(), pieces };
        out.contents = out.place(lines);
        Ok(out)
    }

    /// Finds the chapter and the block each line of the contents leads to.
    fn place(&self, lines: Vec<Line>) -> Vec<Contents> {
        let mut places: HashMap<String, HashMap<String, usize>> = HashMap::new();
        let mut out = Vec::new();
        for (title, depth, (file, place)) in lines {
            let Some(first) = self.pieces.iter().position(|p| p.file.eq_ignore_ascii_case(&file)) else { continue };
            let mut block = 0;
            if let Some(place) = place {
                let known = places.entry(file.clone()).or_insert_with(|| {
                    self.files.text(&file).map(|text| html::parse(&file, &text).1).unwrap_or_default()
                });
                block = known.get(&place).copied().unwrap_or(0);
            }
            let of_file = self.pieces[first..].iter().take_while(|p| p.file == self.pieces[first].file);
            let nth = of_file.take_while(|p| p.range.as_ref().is_some_and(|r| r.end <= block)).count();
            let chapter = (first + nth).min(self.pieces.len() - 1);
            let start = self.pieces[chapter].range.as_ref().map_or(0, |r| r.start);
            out.push(Contents { title, depth, chapter, block: block.saturating_sub(start) });
        }
        out
    }

    /// How many pieces the book comes in. Most are chapters.
    pub fn chapters(&self) -> usize {
        self.pieces.len()
    }

    pub fn chapter(&self, n: usize) -> Result<Chapter, Error> {
        let piece = self.pieces.get(n).ok_or_else(|| broken("no such chapter"))?;
        let mut blocks = html::parse(&piece.file, &self.files.text(&piece.file)?).0;
        if let Some(range) = &piece.range {
            blocks.truncate(range.end);
            blocks.drain(..range.start.min(blocks.len()));
        }
        Ok(Chapter { blocks })
    }

    pub fn picture(&self, file: &str) -> Result<Vec<u8>, Error> {
        self.files.read(file)
    }

    /// How much of the book is behind who has read `within` (from 0 to 1) of a chapter.
    pub fn progress(&self, chapter: usize, within: f64) -> f64 {
        let before: u64 = self.pieces.iter().take(chapter).map(|p| p.weight).sum();
        let here = self.pieces.get(chapter).map_or(0, |p| p.weight) as f64;
        ((before as f64 + here * within.clamp(0.0, 1.0)) / self.weight()).clamp(0.0, 1.0)
    }

    /// The other way round: a chapter, and how much of it.
    pub fn at(&self, progress: f64) -> (usize, f64) {
        let mut left = progress.clamp(0.0, 1.0) * self.weight();
        for (n, piece) in self.pieces.iter().enumerate() {
            let weight = piece.weight as f64;
            // Rounding must not turn a chapter's beginning into the end of the one before.
            if left < weight - 0.5 || n + 1 == self.pieces.len() {
                return (n, (left / weight).clamp(0.0, 1.0));
            }
            left = (left - weight).max(0.0);
        }
        (0, 0.0)
    }

    fn weight(&self) -> f64 {
        self.pieces.iter().map(|p| p.weight).sum::<u64>() as f64
    }
}

/// Title, depth, and the file and place it leads to.
type Line = (String, u8, (String, Option<String>));

/// An attribute of every element of one name.
fn links(text: &str, name: &str, of: &str) -> Vec<String> {
    let (mut out, mut reader) = (Vec::new(), html::reader(text));
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if local(e.name().as_ref()) == name => out.extend(attribute(&e, of)),
            Ok(Event::Eof) | Err(_) => return out,
            Ok(_) => {}
        }
    }
}

/// `<nav epub:type="toc">` with lists in lists.
fn nav_lines(base: &str, text: &str) -> Vec<Line> {
    let (mut out, mut reader): (Vec<Line>, _) = (Vec::new(), html::reader(text));
    let (mut inside, mut depth, mut link): (bool, u8, Option<String>) = (false, 0, None);
    let mut title = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                "nav" => inside = attribute(&e, "type").is_none_or(|t| t.contains("toc")) && out.is_empty(),
                "ol" if inside => depth = depth.saturating_add(1),
                "a" if inside => (link, title) = (attribute(&e, "href"), String::new()),
                _ => {}
            },
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                "nav" => inside = false,
                "ol" if inside => depth = depth.saturating_sub(1),
                "a" => {
                    if let Some(link) = link.take().filter(|_| !title.trim().is_empty()) {
                        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                        out.push((title, depth.saturating_sub(1), resolve(base, &link)));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if link.is_some() => title.push_str(&t),
            Ok(Event::GeneralRef(e)) if link.is_some() => title.push_str(&html::entity(&e)),
            Ok(Event::Eof) | Err(_) => return out,
            Ok(_) => {}
        }
    }
}

/// What came before it: `<navPoint>` in `<navPoint>`.
fn ncx_lines(base: &str, text: &str) -> Vec<Line> {
    let (mut out, mut reader): (Vec<Line>, _) = (Vec::new(), html::reader(text));
    let (mut depth, mut reading, mut title): (u8, bool, String) = (0, false, String::new());
    loop {
        match reader.read_event() {
            Ok(event @ (Event::Start(_) | Event::Empty(_))) => {
                let empty = matches!(event, Event::Empty(_));
                let (Event::Start(e) | Event::Empty(e)) = event else { continue };
                match local(e.name().as_ref()) {
                    "navPoint" if !empty => (depth, title) = (depth.saturating_add(1), String::new()),
                    "text" => reading = depth > 0 && !empty,
                    "content" if depth > 0 => {
                        if let Some(link) = attribute(&e, "src") {
                            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                            out.push((title, depth - 1, resolve(base, &link)));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                "navPoint" => depth = depth.saturating_sub(1),
                "text" => reading = false,
                _ => {}
            },
            Ok(Event::Text(t)) if reading => title.push_str(&t),
            Ok(Event::GeneralRef(e)) if reading => title.push_str(&html::entity(&e)),
            Ok(Event::Eof) | Err(_) => return out,
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Book, open, tests::archive};

    const CONTAINER: &[u8] = br#"<container><rootfiles><rootfile full-path="OEBPS/book.opf"/></rootfiles></container>"#;
    const PACKAGE: &[u8] = br#"<package><metadata><dc:title>Salt &amp; Stone</dc:title></metadata><manifest>
        <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
        <item id="b" href="B%201.xhtml" media-type="application/xhtml+xml"/>
        <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/></manifest>
        <spine toc="ncx"><itemref idref="a"/><itemref idref="b"/></spine></package>"#;
    const TOC: &[u8] = br#"<ncx><navMap><navPoint><navLabel><text>One</text></navLabel><content src="a.xhtml"/>
        <navPoint><navLabel><text>One and a bit</text></navLabel><content src="a.xhtml#bit"/></navPoint></navPoint>
        <navPoint><navLabel><text>Two</text></navLabel><content src="b%201.xhtml"/></navPoint></navMap></ncx>"#;

    fn book(files: &[(&str, &[u8])]) -> Result<Epub, Error> {
        match open(archive(files))? {
            Book::Text(epub) => Ok(epub),
            Book::Pages(_) => panic!("it isn't a comic"),
        }
    }

    #[test]
    fn a_book_has_chapters_and_contents() {
        let b = book(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/book.opf", PACKAGE),
            ("OEBPS/toc.ncx", TOC),
            ("OEBPS/a.xhtml", b"<body><p>First</p><p id='bit'>Second</p></body>"),
            ("OEBPS/B 1.xhtml", b"<body><p>Third</p></body>"),
        ])
        .unwrap();
        assert_eq!((b.title.as_str(), b.chapters()), ("Salt & Stone", 2));
        assert_eq!(b.chapter(0).unwrap().blocks.len(), 2);
        let line = |t: &str, depth, chapter, block| Contents { title: t.into(), depth, chapter, block };
        assert_eq!(b.contents, [line("One", 0, 0, 0), line("One and a bit", 1, 0, 1), line("Two", 0, 1, 0)]);
        for (chapter, within) in [(0, 0.0), (0, 0.5), (1, 0.0), (1, 1.0)] {
            let (c, w) = b.at(b.progress(chapter, within));
            assert_eq!(c, chapter);
            assert!((w - within).abs() < 0.01, "{w} is not {within}");
        }
        assert_eq!(b.progress(1, 1.0), 1.0);
        assert!(b.chapter(7).is_err());
    }

    #[test]
    fn newer_contents_go_first_and_long_files_come_in_pieces() {
        let package = std::str::from_utf8(PACKAGE).unwrap().replace(
            "<manifest>",
            r#"<manifest><item id="n" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
        );
        let filler = "x".repeat(400);
        let long: String = (0..600).map(|n| format!("<p id='p{n}'>{n} {filler}</p>")).collect();
        let nav =
            br#"<nav epub:type="toc"><ol><li><a href="a.xhtml"><b>Be</b>gin</a><ol><li><a href="a.xhtml#p300">On</a>
            </li></ol></li></ol></nav><nav epub:type="landmarks"><ol><li><a href="a.xhtml">Cover</a></li></ol></nav>"#;
        let b = book(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/book.opf", package.as_bytes()),
            ("OEBPS/nav.xhtml", nav),
            ("OEBPS/a.xhtml", long.as_bytes()),
            ("OEBPS/B 1.xhtml", b"<p>Third</p>"),
        ])
        .unwrap();
        assert_eq!(b.chapters(), 4);
        assert_eq!(b.chapter(1).unwrap().blocks.len(), 250);
        assert_eq!(b.chapter(2).unwrap().blocks.len(), 100);
        let on = Contents { title: "On".into(), depth: 1, chapter: 1, block: 50 };
        assert_eq!(b.contents[1..], [on]);
        assert_eq!(b.contents[0].title, "Begin");
    }

    #[test]
    fn a_locked_book_says_so() {
        let locks =
            br#"<encryption><EncryptedData><CipherReference URI="OEBPS/a.xhtml"/></EncryptedData></encryption>"#;
        let files: [(&str, &[u8]); 2] = [("META-INF/container.xml", CONTAINER), ("META-INF/encryption.xml", locks)];
        assert_eq!(book(&files).err(), Some(Error::Locked));
        assert!(matches!(book(&files[..1]).err(), Some(Error::Broken(_))));
    }
}
