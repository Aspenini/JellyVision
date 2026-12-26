//! The part of XHTML that books use, as paragraphs to lay out.

use quick_xml::Reader;
use quick_xml::escape::resolve_html5_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use std::collections::HashMap;
use std::ops::Range;

/// A stretch of text that looks different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// From 1, the largest, to 6.
    Heading(u8, Text),
    /// `inset` counts the lists and quotations around it. The mark is a list's bullet or number.
    Paragraph {
        text: Text,
        inset: u8,
        mark: Option<String>,
    },
    /// Spaces and line breaks count.
    Code(String),
    /// A file of the book.
    Picture(String),
    Line,
}

#[derive(Default)]
struct Style {
    bold: u8,
    italic: u8,
    mono: u8,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    places: HashMap<String, usize>,
    now: Text,
    style: Style,
    heading: Option<u8>,
    inset: u8,
    /// The lists it is in; the numbered ones with the last number.
    lists: Vec<Option<u32>>,
    mark: Option<String>,
    code: u8,
    /// Inside something that isn't text.
    hidden: u8,
}

const HIDDEN: [&str; 6] = ["head", "script", "style", "template", "audio", "video"];
/// These start on a line of their own.
const BLOCKS: [&str; 31] = [
    "p",
    "div",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "main",
    "nav",
    "figure",
    "figcaption",
    "body",
    "table",
    "tbody",
    "thead",
    "tr",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "pre",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hgroup",
];

impl Builder {
    fn push(&mut self, text: &str) {
        if self.hidden > 0 {
            return;
        }
        let start = self.now.text.len();
        if self.code > 0 {
            self.now.text.push_str(text);
        } else {
            // Any run of white space is one space, and none at the start of a line.
            for c in text.chars() {
                let space = matches!(c, ' ' | '\n' | '\r' | '\t');
                let after = self.now.text.chars().next_back();
                if !space {
                    self.now.text.push(c);
                } else if after.is_some_and(|a| !matches!(a, ' ' | '\n' | '\t')) {
                    self.now.text.push(' ');
                }
            }
        }
        let (range, s) = (start..self.now.text.len(), &self.style);
        let (bold, italic, mono) = (s.bold > 0, s.italic > 0, s.mono > 0);
        if range.is_empty() || !(bold || italic || mono) {
            return;
        }
        match self.now.marks.last_mut() {
            Some(m) if m.range.end == start && (m.bold, m.italic, m.mono) == (bold, italic, mono) => {
                m.range.end = range.end;
            }
            _ => self.now.marks.push(Mark { range, bold, italic, mono }),
        }
    }

    /// Ends the paragraph, if there is anything in it.
    fn flush(&mut self) {
        let mut now = std::mem::take(&mut self.now);
        if self.code > 0 {
            let text = now.text.trim_matches('\n');
            if !text.trim().is_empty() {
                self.blocks.push(Block::Code(text.to_owned()));
            }
            return;
        }
        now.text.truncate(now.text.trim_end().len());
        if now.text.is_empty() {
            return;
        }
        let end = now.text.len();
        now.marks.retain_mut(|m| {
            m.range.end = m.range.end.min(end);
            m.range.start < m.range.end
        });
        self.blocks.push(match self.heading {
            Some(level) => Block::Heading(level, now),
            None => Block::Paragraph { text: now, inset: self.inset, mark: self.mark.take() },
        });
    }

    fn style(&mut self, name: &str, on: bool) {
        let count = match name {
            "b" | "strong" | "th" => &mut self.style.bold,
            "i" | "em" | "cite" | "dfn" | "var" => &mut self.style.italic,
            "code" | "kbd" | "samp" | "tt" => &mut self.style.mono,
            _ => return,
        };
        *count = if on { count.saturating_add(1) } else { count.saturating_sub(1) };
    }

    fn start(&mut self, base: &str, name: &str, e: &BytesStart<'_>, empty: bool) {
        if HIDDEN.contains(&name) && !empty {
            self.hidden = self.hidden.saturating_add(1);
        }
        if self.hidden > 0 {
            return;
        }
        if BLOCKS.contains(&name) {
            self.flush();
        }
        if let Some(id) = attribute(e, "id") {
            self.places.entry(id).or_insert(self.blocks.len());
        }
        match name {
            "br" => {
                if self.code == 0 {
                    self.now.text.truncate(self.now.text.trim_end_matches(' ').len());
                }
                self.now.text.push('\n');
            }
            "hr" => {
                self.flush();
                self.blocks.push(Block::Line);
            }
            "img" | "image" => {
                let link = attribute(e, "src").or_else(|| attribute(e, "href"));
                if let Some(link) = link.filter(|l| !l.contains("://") && !l.starts_with("data:")) {
                    self.flush();
                    self.blocks.push(Block::Picture(crate::resolve(base, &link).0));
                }
            }
            _ if empty => {}
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading = name[1..].parse().ok(),
            "ul" => (self.inset, _) = (self.inset.saturating_add(1), self.lists.push(None)),
            "ol" => {
                let first = attribute(e, "start").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
                (self.inset, _) = (self.inset.saturating_add(1), self.lists.push(Some(first.saturating_sub(1))));
            }
            "li" => {
                self.mark = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n = n.saturating_add(1);
                        format!("{n}.")
                    }
                    _ => "•".into(),
                });
            }
            "blockquote" | "dd" => self.inset = self.inset.saturating_add(1),
            "pre" => self.code = self.code.saturating_add(1),
            "td" | "th" if !self.now.text.is_empty() => self.now.text.push('\t'),
            _ => {}
        }
        if !empty {
            self.style(name, true);
        }
    }

    fn end(&mut self, name: &str) {
        if HIDDEN.contains(&name) {
            self.hidden = self.hidden.saturating_sub(1);
            return;
        }
        if self.hidden > 0 {
            return;
        }
        if BLOCKS.contains(&name) {
            self.flush();
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading = None,
            "ul" | "ol" => {
                self.lists.pop();
                self.inset = self.inset.saturating_sub(1);
            }
            "li" => self.mark = None,
            "blockquote" | "dd" => self.inset = self.inset.saturating_sub(1),
            "pre" => self.code = self.code.saturating_sub(1),
            _ => {}
        }
        self.style(name, false);
    }
}

pub(crate) fn attribute(e: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut all = e.attributes();
    // Books are full of small mistakes; one bad attribute shouldn't cost the rest.
    all.with_checks(false).flatten().find(|a| local(a.key.as_ref()) == name).map(|a| {
        let raw = a.value.as_ref();
        quick_xml::escape::unescape_with(raw, resolve_html5_entity).map_or_else(|_| raw.to_owned(), |v| v.into_owned())
    })
}

/// A name without what stands before its colon.
pub(crate) fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The character or characters that `&name;` or `&#8212;` stand for.
pub(crate) fn entity(e: &BytesRef<'_>) -> String {
    match e.resolve_char_ref() {
        Ok(Some(c)) => c.to_string(),
        _ => resolve_html5_entity(e).map_or_else(|| format!("&{};", &**e), str::to_owned),
    }
}

pub(crate) fn reader(text: &str) -> Reader<&[u8]> {
    let mut reader = Reader::from_str(text);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    reader
}

/// The paragraphs of the file `base`, and which of them each named place is at. A damaged file
/// gives as much as can be made out.
pub(crate) fn parse(base: &str, text: &str) -> (Vec<Block>, HashMap<String, usize>) {
    let mut b = Builder::default();
    let mut reader = reader(text);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => b.start(base, &local(e.name().as_ref()).to_ascii_lowercase(), &e, false),
            Ok(Event::Empty(e)) => b.start(base, &local(e.name().as_ref()).to_ascii_lowercase(), &e, true),
            Ok(Event::End(e)) => b.end(&local(e.name().as_ref()).to_ascii_lowercase()),
            Ok(Event::Text(e)) => b.push(&e),
            Ok(Event::CData(e)) => b.push(&e),
            Ok(Event::GeneralRef(e)) => b.push(&entity(&e)),
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
    }
    b.flush();
    let last = b.blocks.len().saturating_sub(1);
    b.places.values_mut().for_each(|at| *at = (*at).min(last));
    (b.blocks, b.places)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str) -> Block {
        Block::Paragraph { text: Text { text: text.into(), marks: vec![] }, inset: 0, mark: None }
    }

    #[test]
    fn a_page_becomes_paragraphs() {
        let (blocks, places) = parse(
            "text/a.xhtml",
            r#"<?xml version="1.0"?><!DOCTYPE html><html><head><title>No</title><style>p{}</style></head><body>
               <h1 id="top">The  <em>End</em></h1>
               <p>One&nbsp;&mdash; two
                  <b>three</b><i> four</i>.<br/>Five &#38; six</p><p> </p>
               <div><img src="../i/x.png" alt=""/></div><hr/>
               <ol start="3"><li>c</li><li><p id="d">d</p><ul><li>e</li></ul></li></ol>
               <blockquote><p>said</p></blockquote><pre>a
  b</pre><table><tr><th>x</th><td>y</td></tr></table></body></html>"#,
        );
        let mark = |range, bold, italic| Mark { range, bold, italic, mono: false };
        let item = |t: &str, inset, m: &str| Block::Paragraph {
            text: Text { text: t.into(), marks: vec![] },
            inset,
            mark: (!m.is_empty()).then(|| m.into()),
        };
        assert_eq!(blocks[0], Block::Heading(1, Text { text: "The End".into(), marks: vec![mark(4..7, false, true)] }));
        let Block::Paragraph { text, .. } = &blocks[1] else { panic!() };
        assert_eq!(text.text, "One\u{a0}— two three four.\nFive & six");
        assert_eq!(text.marks.iter().map(|m| &text.text[m.range.clone()]).collect::<Vec<_>>(), ["three", " four"]);
        assert_eq!(
            blocks[2..9],
            [
                Block::Picture("i/x.png".into()),
                Block::Line,
                item("c", 1, "3."),
                item("d", 1, "4."),
                item("e", 2, "•"),
                item("said", 1, ""),
                Block::Code("a\n  b".into()),
            ]
        );
        assert!(matches!(&blocks[9], Block::Paragraph { text, .. } if text.text == "x\ty"));
        assert_eq!((places["top"], places["d"]), (0, 5));
    }

    #[test]
    fn mistakes_in_a_page_cost_little() {
        let (blocks, _) = parse("a", "<p>One & two</b> three<p>Four &nosuch; five</div>");
        assert_eq!(blocks, [paragraph("One & two three"), paragraph("Four &nosuch; five")]);
        assert_eq!(parse("a", "").0, []);
    }
}
