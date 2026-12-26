//! Books made of text: opening them, and a page that scrolls through one chapter after another.

use crate::icons::*;
use crate::lang::{tr, trf};
use crate::leaf::Plate;
use crate::pad::Pad;
use crate::parts::{self, Room, round};
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::reading::{Block, Chapter, Epub, Error, Text};
use jellyvision_core::{Book, BookError, Command, Item, Leaf, Place, Sheet};
use rune::{
    Cursor, El, Family, Image, Key, KeyEvent, ScrollSpec, Span, SurfaceFit, TextStyle, Transition, Tx, col, el, memo,
    rich, row, rule, text,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Seconds at a place until it is worth remembering.
const SETTLED: f64 = 4.0;
/// What Jellyfin's own apps count to a whole book.
const TICKS: f64 = 10_000_000.0;
/// Height of the bar at the top.
const BAR: f32 = 64.0;
/// Letters, from the smallest to the largest.
const SIZES: [f32; 9] = [14.0, 16.0, 18.0, 20.0, 23.0, 26.0, 30.0, 35.0, 42.0];
/// What Windows, macOS and Linux have for long texts.
const SERIF: Family = Family::Named("Georgia, Charter, Noto Serif, DejaVu Serif, Liberation Serif");

/// Where to go once a chapter is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// A share of it, from 0 to 1.
    Share(f32),
    Block(usize),
}

pub(crate) struct Reading {
    pub item: Item,
    book: Arc<Book>,
    pub chapter: usize,
    /// `None` when that part of the file is damaged.
    chapters: HashMap<usize, Option<Arc<Sheet>>>,
    pictures: HashMap<String, Plate>,
    /// Goes up with every picture that arrives.
    seen: u64,
    /// How far the chapter is scrolled, and how far it can be.
    scroll: Rc<Cell<[f32; 2]>>,
    goal: Option<Goal>,
    /// How much of the book lies behind, as shown and as last remembered.
    pub share: f64,
    told: f64,
    moved: f64,
    /// The list of chapters is open.
    pub contents: bool,
}

impl Reading {
    fn epub(&self) -> &Epub {
        match &*self.book {
            Book::Text(epub) => epub,
            Book::Pages(_) => unreachable!("only books of text are read here"),
        }
    }

    fn key(&self) -> String {
        format!("read-{}", self.chapter)
    }

    fn open(&self) -> Option<&Chapter> {
        match self.chapters.get(&self.chapter)?.as_deref() {
            Some(Sheet::Chapter(chapter)) => Some(chapter),
            _ => None,
        }
    }

    /// The last line of the contents that lies before what is open.
    fn heading(&self) -> Option<usize> {
        self.epub().contents.iter().rposition(|c| c.chapter <= self.chapter)
    }

    fn place(&self) -> Place {
        Place { item: self.item.id.clone(), ticks: (self.share * TICKS) as i64, share: self.share as f32 }
    }
}

/// Why a book can't be read, in words.
fn why(e: &BookError) -> String {
    match e {
        BookError::NotAllowed => tr("The server doesn't let this account have files. Whoever runs it can allow \
            downloads in the user's settings.")
        .into(),
        BookError::TooLarge => tr("This book is too large to open here.").into(),
        BookError::Offline => tr("The book isn't stored on this computer, and the server can't be reached.").into(),
        BookError::Api(e) => trf!("The server didn't send the book: {why}", why = crate::trouble::reason(e)),
        BookError::Book(Error::Unknown("")) => {
            tr("Files of this kind can't be read here. EPUB, PDF and CBZ can.").into()
        }
        BookError::Book(Error::Unknown(kind)) => {
            trf!("{kind} files can't be read here. EPUB, PDF and CBZ can.", kind = kind)
        }
        BookError::Book(Error::Locked) => tr("This book is locked with a password or copy protection.").into(),
        BookError::Book(Error::Broken(why)) => trf!("The file is damaged: {why}", why = why),
    }
}

impl Ui {
    pub(crate) fn read(&mut self, item: &Item) {
        self.unread = None;
        self.opening = Some((item.clone(), 0.0));
        self.engine.send(Command::Read(item.id.clone()));
    }

    pub(crate) fn book_coming(&mut self, id: &str, part: f32) -> bool {
        match &mut self.opening {
            Some((item, known)) if item.id == id => *known = part,
            _ => return false,
        }
        true
    }

    pub(crate) fn book_arrived(&mut self, id: &str, answer: Result<Arc<Book>, BookError>, tx: &mut Tx) -> bool {
        let Some((item, _)) = self.opening.take_if(|o| o.0.id == id) else { return false };
        match answer {
            Ok(book) if matches!(*book, Book::Pages(_)) => self.leaf_through(item, book, tx),
            Ok(book) => self.start_reading(item, book, tx),
            Err(e) => self.unread = Some((item.id, why(&e))),
        }
        true
    }

    fn start_reading(&mut self, item: Item, book: Arc<Book>, tx: &mut Tx) {
        let Book::Text(epub) = &*book else { return };
        let share = (item.user_data.playback_position_ticks as f64 / TICKS).clamp(0.0, 1.0);
        let (chapter, within) = epub.at(share);
        let within = within as f32;
        self.reading = Some(Reading {
            item,
            book,
            chapter,
            chapters: HashMap::new(),
            pictures: HashMap::new(),
            seen: 0,
            scroll: Rc::default(),
            goal: Some(Goal::Share(within)),
            share,
            told: share,
            moved: self.clock,
            contents: false,
        });
        self.fetch_chapters();
        tx.blur();
    }

    pub(crate) fn close_book(&mut self, tx: &mut Tx) {
        self.remember_line();
        if self.reading.take().is_some() && matches!(self.page(), Page::Detail(_)) {
            tx.focus_when_shown("play", tx.focus_visible());
        }
    }

    /// Tells the server how far it was read, if that isn't known yet.
    pub(crate) fn remember_line(&mut self) {
        let Some(r) = &mut self.reading else { return };
        let [at, max] = r.scroll.get();
        if r.chapter + 1 == r.epub().chapters() && r.open().is_some() && r.goal.is_none() && at >= max - 40.0 {
            self.engine.send(Command::SetPlayed(r.item.id.clone(), true));
        } else if (r.told - r.share).abs() > 0.0005 {
            r.told = r.share;
            self.engine.send(Command::KeepPlace(r.place()));
        }
    }

    /// The open chapter, and the one after it.
    fn fetch_chapters(&mut self) {
        let Some(r) = &mut self.reading else { return };
        let (at, count) = (r.chapter, r.epub().chapters());
        r.chapters.retain(|n, _| n.abs_diff(at) <= 2);
        for n in (at..=at + 1).filter(|n| *n < count && !r.chapters.contains_key(n)) {
            self.engine.send(Command::Leaf(r.item.id.clone(), r.book.clone(), Leaf::Chapter(n)));
        }
        let names = r.open().into_iter().flat_map(|c| &c.blocks).filter_map(|b| match b {
            Block::Picture(name) if !r.pictures.contains_key(name) => Some(name.clone()),
            _ => None,
        });
        let names: Vec<String> = names.collect();
        for name in names {
            self.engine.send(Command::Leaf(r.item.id.clone(), r.book.clone(), Leaf::Picture(name.clone())));
            r.pictures.insert(name, Plate::asked(1));
        }
    }

    pub(crate) fn leaf_arrived(&mut self, id: &str, leaf: Leaf, sheet: Option<Arc<Sheet>>) -> bool {
        if let Leaf::Page(n, width) = leaf {
            return self.plate_arrived(id, n, width, sheet.as_deref());
        }
        let Some(r) = self.reading.as_mut().filter(|r| r.item.id == id) else { return false };
        match leaf {
            Leaf::Chapter(n) => {
                r.chapters.insert(n, sheet);
                let open = n == r.chapter;
                if open {
                    self.fetch_chapters();
                }
                return open;
            }
            Leaf::Picture(name) => {
                if let Some(plate) = r.pictures.get_mut(&name) {
                    plate.arrive(&self.art, sheet.as_deref());
                    r.seen += u64::from(plate.missing);
                    return plate.missing;
                }
            }
            Leaf::Page(..) => {}
        }
        false
    }

    fn go_to_chapter(&mut self, chapter: usize, goal: Goal, tx: &mut Tx) {
        let Some(r) = &mut self.reading else { return };
        if chapter >= r.epub().chapters() {
            return;
        }
        r.goal = Some(goal);
        if chapter != r.chapter {
            r.chapter = chapter;
            r.pictures.clear();
            r.scroll = Rc::default();
        }
        self.fetch_chapters();
        tx.wake_after(Duration::from_millis(1));
    }

    fn next_chapter(&mut self, on: bool, tx: &mut Tx) {
        let Some(r) = &self.reading else { return };
        let (at, last) = (r.chapter, r.epub().chapters() - 1);
        if on && at == last {
            self.say(tr("That was the last page.").into());
        } else if on || at > 0 {
            self.go_to_chapter(if on { at + 1 } else { at - 1 }, Goal::Share(0.0), tx);
        } else {
            self.go_to_chapter(0, Goal::Share(0.0), tx);
        }
    }

    /// Moves by so many points, and at the chapter's end on to the next one.
    fn scroll_book(&mut self, by: f32, tx: &mut Tx) {
        let Some(r) = &self.reading else { return };
        let key = r.key();
        tx.read_scroll_offset(key.clone(), move |s: &mut Ui, at, tx| {
            let Some(at) = at else { return };
            let (now, max) = (at.offset[1], at.max[1]);
            let Some(chapter) = s.reading.as_ref().map(|r| r.chapter) else { return };
            if by > 0.0 && now >= max - 1.0 {
                s.next_chapter(true, tx);
            } else if by < 0.0 && now <= 1.0 {
                if chapter > 0 {
                    s.go_to_chapter(chapter - 1, Goal::Share(1.0), tx);
                }
            } else {
                tx.scroll_to(key, 0.0, (now + by).clamp(0.0, max));
            }
        });
    }

    fn turn_book_page(&mut self, on: bool, tx: &mut Tx) {
        // A line or two of the last page stays, to find one's place by.
        let page = (self.room.get().h - BAR) * 0.88;
        self.scroll_book(if on { page } else { -page }, tx);
    }

    fn size_book(&mut self, larger: bool, tx: &mut Tx) {
        let now = self.config.reading_size;
        let to = if larger {
            SIZES.into_iter().find(|s| *s > now + 0.1)
        } else {
            SIZES.into_iter().rev().find(|s| *s < now - 0.1)
        };
        let Some(to) = to else { return };
        // The same lines stay in the window, more or less.
        if let Some(r) = &mut self.reading {
            let [at, max] = r.scroll.get();
            r.goal = Some(Goal::Share(if max > 0.0 { at / max } else { 0.0 }));
        }
        self.configure(|c| c.reading_size = to);
        tx.wake_after(Duration::from_millis(1));
    }

    fn show_contents(&mut self, tx: &mut Tx) {
        let Some(r) = &mut self.reading else { return };
        if r.epub().contents.is_empty() {
            return self.say(tr("This book has no table of contents.").into());
        }
        r.contents = true;
        let here = r.heading().map_or_else(|| "contents-close".into(), |n| format!("contents-{n}"));
        tx.focus_when_shown(here.clone(), tx.focus_visible());
        tx.scroll_center_in("contents-list", here);
    }

    pub(crate) fn follow_reading(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(r) = &mut self.reading else { return false };
        let mut changed = false;
        for plate in r.pictures.values_mut() {
            if plate.poll() {
                r.seen += 1;
                changed = true;
            }
        }
        if r.open().is_none() {
            return changed;
        }
        if let Some(goal) = r.goal {
            let (key, chapter) = (r.key(), r.chapter);
            tx.read_scroll_offset(key.clone(), move |s: &mut Ui, at, tx| {
                let Some(r) = s.reading.as_mut().filter(|r| r.chapter == chapter && r.goal == Some(goal)) else {
                    return;
                };
                let Some(at) = at else { return };
                r.goal = None;
                match goal {
                    Goal::Share(share) => tx.scroll_to_instant(key, 0.0, at.max[1] * share),
                    Goal::Block(0) => tx.scroll_to_instant(key, 0.0, 0.0),
                    Goal::Block(n) => tx.read_layout(format!("block-{n}"), move |_: &mut Ui, rect, tx| {
                        if let Some([_, y, ..]) = rect {
                            tx.scroll_to_instant(key, 0.0, (at.offset[1] + y - BAR - 20.0).clamp(0.0, at.max[1]));
                        }
                    }),
                }
            });
            tx.wake_after(Duration::from_millis(30));
            return changed;
        }
        let [at, max] = r.scroll.get();
        let within = if max > 1.0 { (at / max).clamp(0.0, 1.0) } else { 0.0 };
        let share = r.epub().progress(r.chapter, f64::from(within));
        if (share - r.share).abs() > 0.0002 {
            changed |= percent(share) != percent(r.share);
            r.share = share;
            r.moved = clock;
        }
        if (r.told - r.share).abs() > 0.0005 {
            if clock >= r.moved + SETTLED {
                r.told = r.share;
                self.engine.send(Command::KeepPlace(r.place()));
            } else {
                tx.wake_after(Duration::from_secs_f64(r.moved + SETTLED - clock));
            }
        }
        changed
    }

    // ---- Keys and controller ----

    pub(crate) fn on_book_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(r) = &self.reading else { return false };
        let chapters = r.epub().chapters();
        let free = !(tx.focus_visible() && tx.focused().is_some());
        let line = self.config.reading_size * 1.6 * 3.0;
        match &event.key {
            Key::Escape | Key::BrowserBack | Key::Backspace => self.close_book(tx),
            Key::Down => self.scroll_book(line, tx),
            Key::Up if free => self.scroll_book(-line, tx),
            Key::Up => tx.blur(),
            Key::Right if free => self.turn_book_page(true, tx),
            Key::Left if free => self.turn_book_page(false, tx),
            Key::PageDown => self.turn_book_page(true, tx),
            Key::PageUp => self.turn_book_page(false, tx),
            Key::Home => self.go_to_chapter(0, Goal::Share(0.0), tx),
            Key::End => self.go_to_chapter(chapters - 1, Goal::Share(1.0), tx),
            Key::Enter if free => tx.focus_when_shown("read-contents", true),
            Key::Function(11) => tx.toggle_full_screen(),
            Key::Text(t) => match t.to_lowercase().as_str() {
                " " => self.turn_book_page(!event.mods.shift, tx),
                "+" | "=" => self.size_book(true, tx),
                "-" => self.size_book(false, tx),
                "n" => self.next_chapter(true, tx),
                "p" => self.next_chapter(false, tx),
                "c" => self.show_contents(tx),
                "f" => tx.toggle_full_screen(),
                digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                    let Some(r) = &self.reading else { return false };
                    let (chapter, within) = r.epub().at(f64::from(digit.as_bytes()[0] - b'0') / 10.0);
                    self.go_to_chapter(chapter, Goal::Share(within as f32), tx);
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Whether the reader has a use for a button that means something else elsewhere.
    pub(crate) fn on_book_pad(&mut self, pad: Pad, tx: &mut Tx) -> bool {
        match pad {
            Pad::LeftShoulder => self.next_chapter(false, tx),
            Pad::RightShoulder => self.next_chapter(true, tx),
            Pad::LeftTrigger => self.size_book(false, tx),
            Pad::RightTrigger => self.size_book(true, tx),
            Pad::LookUp => self.scroll_book(-60.0, tx),
            Pad::LookDown => self.scroll_book(60.0, tx),
            Pad::LookLeft | Pad::LookRight | Pad::West => {}
            Pad::North => self.show_contents(tx),
            _ => return false,
        }
        true
    }
}

fn percent(share: f64) -> u32 {
    (share * 100.0).round() as u32
}

pub(crate) fn view(s: &Ui, room: Room, r: &Reading, full: bool) -> El {
    let t = &s.theme;
    let small =
        |key: &str, glyph, label: &str| round(s, key, glyph, label, false).size(42.0, 42.0).fill(t.text.alpha(0.0));
    let heading = r.heading().map(|n| r.epub().contents[n].title.as_str()).filter(|h| !h.is_empty());
    let share = trf!("{n} %", n = percent(r.share));
    let under = match heading {
        Some(heading) => format!("{share}  ·  {heading}"),
        None => share,
    };
    let bar = row()
        .key("read-bar")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, BAR)
        .px(room.gutter.min(28.0))
        .gap(8.0)
        .items_center()
        .fill(t.bg)
        .child(small("read-close", &BACK, tr("Close")).on_press(|s: &mut Ui, tx: &mut Tx| s.close_book(tx)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(r.item.name.clone()).font(font::CARD).color(t.text).truncate())
                .child(text(under).font(font::META).color(t.faint).truncate()),
        )
        .child(
            small("read-contents", &CHAPTERS, tr("Contents")).on_press(|s: &mut Ui, tx: &mut Tx| s.show_contents(tx)),
        )
        .child(
            small("read-smaller", &TEXT_SMALLER, tr("Smaller letters"))
                .on_press(|s: &mut Ui, tx: &mut Tx| s.size_book(false, tx)),
        )
        .child(
            small("read-larger", &TEXT_LARGER, tr("Larger letters"))
                .on_press(|s: &mut Ui, tx: &mut Tx| s.size_book(true, tx)),
        )
        .children((room.w >= 560.0).then(|| {
            small("read-full", if full { &WINDOWED } else { &FULL }, tr("Full screen"))
                .on_press(|_: &mut Ui, tx: &mut Tx| tx.toggle_full_screen())
        }));
    let size = s.config.reading_size;
    let w = (room.w - 48.0).min(size * 36.0);
    let page = match (r.open(), r.chapters.get(&r.chapter)) {
        (Some(chapter), _) => {
            let scroll = r.scroll.clone();
            let version = (r.seen, size.to_bits(), w.to_bits(), room.h.to_bits(), s.config.theme as u8);
            let blocks = memo(format!("{}-text", r.key()), version, || {
                col().w(w).gap(size * 0.8).children(
                    chapter
                        .blocks
                        .iter()
                        .enumerate()
                        .map(|(n, b)| block(s, room, r, b, w, size).key(format!("block-{n}"))),
                )
            });
            col()
                .key(r.key())
                .pin(Some(0.0), Some(BAR), None, None)
                .size(room.w, room.h - BAR)
                .scroll(ScrollSpec { stick_bottom: false })
                .on_scroll_offset(move |at| scroll.set([at.offset[1], at.max[1]]))
                .items_center()
                .child(el().h(20.0))
                .child(blocks)
                .child(turning(s, r, w))
                .child(el().h(60.0))
        }
        (None, Some(None)) => el().pin(Some(0.0), Some(BAR), None, None).size(room.w, room.h - BAR).center().child(
            col()
                .gap(18.0)
                .items_center()
                .child(parts::empty(
                    s,
                    tr("This part of the book can't be shown"),
                    tr("The file is damaged here. The other chapters may be fine."),
                ))
                .child(turning(s, r, w)),
        ),
        _ => el(),
    };
    el().key("read")
        .role("document")
        .label(r.item.name.clone())
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(t.bg)
        .on_key_preview(|s: &mut Ui, e, tx| {
            // After a click on a button these still mean the text, not the button.
            let ours = matches!(&e.key, Key::Left | Key::Right | Key::Up | Key::Down)
                || matches!(&e.key, Key::Text(t) if t == " ");
            ours && !s.has_dialog() && !tx.focus_visible() && s.on_book_key(e, tx)
        })
        .child(page)
        .child(bar)
        .children(r.contents.then(|| contents(s, room, r)))
}

/// The ways on at a chapter's end.
fn turning(s: &Ui, r: &Reading, w: f32) -> El {
    let last = r.chapter + 1 == r.epub().chapters();
    let step = |key: &str, label: &str, on: bool| {
        parts::button(s, key, None, label, on).on_press(move |s: &mut Ui, tx: &mut Tx| s.next_chapter(on, tx))
    };
    row()
        .w(w)
        .mt(46.0)
        .gap(10.0)
        .flex_wrap()
        .justify_center()
        .children((r.chapter > 0).then(|| step("read-previous", tr("Previous chapter"), false)))
        .child(if last {
            parts::button(s, "read-done", None, tr("Close the book"), true)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.close_book(tx))
        } else {
            step("read-next", tr("Next chapter"), true)
        })
}

fn words(t: &Text, style: TextStyle, color: rune::Color, w: f32) -> El {
    let spans: Vec<Span> = t
        .marks
        .iter()
        .map(|m| {
            let mut span = Span::new(m.range.start, m.range.end);
            if m.bold {
                span = span.weight(700.0);
            }
            span.italic = m.italic;
            span.mono = m.mono;
            span
        })
        .collect();
    rich(t.text.clone(), spans).font(style).color(color).w(w).wrap()
}

fn block(s: &Ui, room: Room, r: &Reading, b: &Block, w: f32, size: f32) -> El {
    let t = &s.theme;
    let body = TextStyle::new(size, 420.0).lh((size * 1.6).round()).family(SERIF);
    match b {
        Block::Heading(level, words_) => {
            let factor = [1.75, 1.45, 1.22, 1.1, 1.0, 1.0][usize::from(level.saturating_sub(1).min(5))];
            let large = (size * factor).round();
            let style = TextStyle::new(large, 680.0).lh((large * 1.25).round()).family(SERIF);
            col().w(w).pt(size * 0.7).child(words(words_, style, t.text, w))
        }
        Block::Paragraph { text: words_, inset, mark } => {
            // However deep it is in lists, there is room for a few words.
            let inset = (f32::from(*inset) * size * 1.5).min(w * 0.4);
            let ink = t.text.alpha(if t.dark { 0.88 } else { 0.95 });
            let own = words(words_, body, ink, w - inset);
            match mark {
                Some(mark) => row()
                    .w(w)
                    .child(
                        row().w(inset).pr(size * 0.55).justify_end().child(text(mark.clone()).font(body).color(t.soft)),
                    )
                    .child(own),
                None => row().w(w).pl(inset).child(own),
            }
        }
        Block::Code(code) => col().w(w).padding(14.0).radius(8.0).fill(t.raised).child(
            text(code.clone())
                .font(TextStyle::new((size * 0.85).round(), 450.0).mono().lh((size * 1.35).round()))
                .color(t.text)
                .max_w(w - 28.0)
                .wrap(),
        ),
        Block::Line => row().w(w).justify_center().py(size * 0.6).child(rule(1.0, t.line).w(w * 0.3)),
        Block::Picture(name) => {
            let plate = r.pictures.get(name);
            let found = plate.and_then(Plate::image).and_then(|i| Some((i, i.size()?)));
            match found {
                Some((image, size)) => drawing(s, room, image, size, w),
                None if plate.is_some_and(|p| p.missing) => el(),
                None => el().size(w, 160.0),
            }
        }
    }
}

/// As large as it was made, if there is room for that.
fn drawing(s: &Ui, room: Room, image: &Image, [iw, ih]: [u32; 2], w: f32) -> El {
    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
    let high = (room.h - BAR) * 0.88;
    let scale = (w / iw).min(high / ih).min(1.6 / s.density.get().max(1.0));
    row().w(w).justify_center().child(el().size(iw * scale, ih * scale).pixels_fit(image.pixels(), SurfaceFit::Fit))
}

fn contents(s: &Ui, room: Room, r: &Reading) -> El {
    let t = &s.theme;
    let here = r.heading();
    let wide = 520.0;
    let w = (room.w - 40.0).min(wide) - 48.0;
    let lines = r.epub().contents.iter().enumerate().map(|(n, c)| {
        let (chapter, block, on) = (c.chapter, c.block, here == Some(n));
        row()
            .key(format!("contents-{n}"))
            .role("link")
            .label(c.title.clone())
            .a11y_selected(on)
            .w(w)
            .min_h(40.0)
            .py(8.0)
            .pl(12.0 + f32::from(c.depth.min(5)) * 20.0)
            .pr(12.0)
            .items_center()
            .radius(10.0)
            .fill(t.text.alpha(if on { 0.1 } else { 0.0 }))
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .focus_ring(2.5, -2.0, t.accent)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui, tx: &mut Tx| {
                if let Some(r) = &mut s.reading {
                    r.contents = false;
                }
                s.go_to_chapter(chapter, Goal::Block(block), tx);
            })
            .child(
                text(c.title.clone())
                    .font(font::CARD)
                    .color(if on { t.accent } else { t.text })
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            )
    });
    let list = parts::dialog_list("contents-list", room, lines);
    let close = |s: &mut Ui| {
        if let Some(r) = &mut s.reading {
            r.contents = false;
        }
    };
    parts::dialog(s, room, ("contents", tr("Contents")), wide, close, [list]).transition(Transition::opacity())
}
