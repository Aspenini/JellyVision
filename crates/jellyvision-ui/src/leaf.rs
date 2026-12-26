//! Pictures one at a time, over the whole window: photos, and the pages of comics and PDFs.

use crate::art::{self, Art};
use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::pad::Pad;
use crate::pages::{control, white};
use crate::parts::Room;
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::api::UserData;
use jellyvision_core::{Book, Card, Command, ImageRef, Item, ItemKind, Leaf, Network, Place, Sheet};
use rune::{Color, Cursor, El, Icon, Image, Key, KeyEvent, SurfaceFit, Transition, Tx, col, el, row, text};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::Arc;
use std::time::Duration;

/// Seconds the controls stay after the last sign of the user.
const CONTROLS: f64 = 3.2;
/// Seconds on a page until it is worth remembering.
const SETTLED: f64 = 4.0;
/// Seconds a slideshow waits for a picture that isn't there yet.
const PATIENCE: f64 = 8.0;
/// Times the size at which all of it is in the window.
const LARGEST: f32 = 8.0;
/// How far an arrow key moves an enlarged picture.
const STEP: f32 = 120.0;
/// What Jellyfin's own apps count to a page.
const TICKS: i64 = 10_000;

/// The photos there are to leaf through, in the order they were in where one was opened.
pub(crate) enum Roll {
    Items(Vec<Item>),
    /// A library, which may have tens of thousands, and where in it the photos are.
    Cards(Arc<[Card]>, Vec<usize>),
}

impl Roll {
    fn len(&self) -> usize {
        match self {
            Self::Items(all) => all.len(),
            Self::Cards(_, at) => at.len(),
        }
    }

    fn get(&self, n: usize) -> Option<Item> {
        match self {
            Self::Items(all) => all.get(n).cloned(),
            Self::Cards(cards, at) => cards.get(*at.get(n)?).map(crate::pages::item_of),
        }
    }

    fn find(&self, id: &str) -> Option<usize> {
        match self {
            Self::Items(all) => all.iter().position(|i| i.id == id),
            Self::Cards(cards, at) => at.iter().position(|n| cards[*n].id == id),
        }
    }
}

/// A picture out of a book, on its way or here.
#[derive(Default)]
pub(crate) struct Plate {
    ready: Option<Image>,
    coming: Option<Image>,
    /// How many pixels wide it was asked for.
    asked: u32,
    pub missing: bool,
}

impl Plate {
    pub fn asked(width: u32) -> Self {
        Self { asked: width, ..Self::default() }
    }

    pub fn arrive(&mut self, art: &Art, sheet: Option<&Sheet>) {
        self.coming = match sheet {
            Some(Sheet::Picture(data)) => Some(art.decode(data)),
            Some(Sheet::Pixels(w, h, data)) => Some(art.pixels(*w, *h, data)),
            _ => None,
        };
        self.missing = self.coming.is_none() && self.ready.is_none();
    }

    /// Whether there is something new to see.
    pub fn poll(&mut self) -> bool {
        let Some(image) = &self.coming else { return false };
        if image.error().is_some() {
            self.coming = None;
            self.missing = self.ready.is_none();
        } else if art::is_ready(image) {
            self.ready = self.coming.take();
        } else {
            return false;
        }
        true
    }

    pub fn image(&self) -> Option<&Image> {
        self.ready.as_ref()
    }
}

pub(crate) enum Pages {
    Photos {
        roll: Roll,
        /// The one that is open, with as much as is known about it.
        now: Box<Item>,
        /// What changed since the roll was made.
        marks: HashMap<String, UserData>,
    },
    Book {
        item: Box<Item>,
        book: Arc<Book>,
        plates: HashMap<usize, Plate>,
        /// The page that was last remembered.
        told: usize,
    },
}

pub(crate) struct Leafing {
    pub pages: Pages,
    pub at: usize,
    count: usize,
    turned: f64,
    /// 1 has all of it in the window.
    pub zoom: f32,
    /// How far its middle is from the window's.
    pan: (f32, f32),
    /// Where it was when a finger or the mouse took hold of it.
    held: (f32, f32),
    /// How far it is being pulled aside, to turn the page.
    pull: f32,
    /// A slideshow is on, and when the next one comes.
    pub slide: Option<f64>,
    pub controls: bool,
    until: f64,
    pub info: bool,
}

impl Leafing {
    fn new(pages: Pages, at: usize, count: usize, clock: f64) -> Self {
        Self {
            pages,
            at,
            count,
            turned: clock,
            zoom: 1.0,
            pan: (0.0, 0.0),
            held: (0.0, 0.0),
            pull: 0.0,
            slide: None,
            controls: true,
            until: clock + CONTROLS,
            info: false,
        }
    }

    pub fn item(&self) -> &Item {
        match &self.pages {
            Pages::Photos { now, .. } => now,
            Pages::Book { item, .. } => item,
        }
    }

    fn is_book(&self) -> bool {
        matches!(self.pages, Pages::Book { .. })
    }

    /// Where the picture is and how large, in the window's points.
    fn frame(&self, room: Room, [w, h]: [u32; 2]) -> [f32; 4] {
        let (w, h) = fitted(room, [w, h]);
        let (w, h) = (w * self.zoom, h * self.zoom);
        [(room.w - w) / 2.0 + self.pan.0 + self.pull, (room.h - h) / 2.0 + self.pan.1, w, h]
    }

    /// Keeps an enlarged picture from being pushed out of the window.
    fn hold(&mut self, room: Room, size: [u32; 2]) {
        let [_, _, w, h] = self.frame(room, size);
        let (x, y) = (((w - room.w) / 2.0).max(0.0), ((h - room.h) / 2.0).max(0.0));
        self.pan = (self.pan.0.clamp(-x, x), self.pan.1.clamp(-y, y));
    }

    fn photo(&self, n: usize, width: f32) -> Option<ImageRef> {
        let Pages::Photos { roll, now, .. } = &self.pages else { return None };
        if n == self.at { art::poster_of(now, width) } else { art::poster_of(&roll.get(n)?, width) }
    }

    /// More about the photo that is open.
    pub fn know(&mut self, item: Item) {
        if let Pages::Photos { now, .. } = &mut self.pages {
            **now = item;
        }
    }

    pub fn mark(&mut self, id: &str, data: &UserData) {
        match &mut self.pages {
            Pages::Photos { now, marks, .. } => {
                if now.id == id {
                    now.user_data = data.clone();
                }
                marks.insert(id.into(), data.clone());
            }
            Pages::Book { item, .. } if item.id == id => item.user_data = data.clone(),
            Pages::Book { .. } => {}
        }
    }
}

/// The size at which all of a picture is in the window.
fn fitted(room: Room, [w, h]: [u32; 2]) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let scale = (room.w / w).min(room.h / h);
    (w * scale, h * scale)
}

/// How many pixels wide a picture is worth asking for, whatever its shape turns out to be.
fn wanted(room: Room, density: f32, zoom: f32) -> f32 {
    room.w.min(room.h * 1.6) * density * zoom
}

impl Ui {
    /// Opens a photo over the page, and anything else on a page of its own.
    pub(crate) fn enter(&mut self, item: &Item, tx: &mut Tx) {
        if item.kind == ItemKind::Photo {
            self.look_at(item, false, tx);
        } else {
            self.open(Page::Detail(item.id.clone()), tx);
        }
    }

    /// Whatever photos stand around this one on the page it is on.
    fn roll_around(&self, item: &Item) -> Roll {
        let photos = |all: &[Item]| all.iter().filter(|i| i.kind == ItemKind::Photo).cloned().collect::<Vec<_>>();
        let has = |all: &[Item]| all.iter().any(|i| i.id == item.id);
        let found = match self.page() {
            Page::Library(id) => {
                if let Some(shelf) = self.shelf.as_ref().filter(|s| s.id == *id) {
                    let at = shelf.cards.iter().enumerate().filter(|(_, c)| c.kind == ItemKind::Photo).map(|(n, _)| n);
                    return Roll::Cards(shelf.cards.clone(), at.collect());
                }
                None
            }
            Page::Detail(_) => self.detail.as_ref().and_then(|d| d.titles.as_deref()),
            Page::Home => self.home.iter().flatten().map(|r| &*r.items).find(|r| has(r)),
            Page::Search => self.results.as_ref().map(|r| r.items.as_slice()),
            _ => None,
        };
        Roll::Items(found.filter(|all| has(all)).map_or_else(|| vec![item.clone()], photos))
    }

    pub(crate) fn look_at(&mut self, item: &Item, slide: bool, tx: &mut Tx) {
        let roll = self.roll_around(item);
        let (at, count) = (roll.find(&item.id).unwrap_or(0), roll.len());
        let pages = Pages::Photos { roll, now: Box::new(item.clone()), marks: HashMap::new() };
        self.leafing = Some(Leafing::new(pages, at, count, self.clock));
        self.show_leaf_controls(tx);
        if slide {
            self.toggle_slides(tx);
        }
    }

    /// The first photo of an album, and then one after the other.
    pub(crate) fn show_slides(&mut self, tx: &mut Tx) {
        let titles = self.detail.iter().flat_map(|d| d.titles.iter().flatten());
        if let Some(first) = titles.into_iter().find(|i| i.kind == ItemKind::Photo).cloned() {
            self.look_at(&first, true, tx);
        }
    }

    pub(crate) fn leaf_through(&mut self, item: Item, book: Arc<Book>, tx: &mut Tx) {
        let Book::Pages(pages) = &*book else { return };
        let count = pages.count();
        let at = usize::try_from(item.user_data.playback_position_ticks / TICKS).unwrap_or(0).min(count - 1);
        let pages = Pages::Book { item: Box::new(item), book, plates: HashMap::new(), told: at };
        self.leafing = Some(Leafing::new(pages, at, count, self.clock));
        self.fetch_plates();
        self.show_leaf_controls(tx);
    }

    pub(crate) fn close_leaf(&mut self, tx: &mut Tx) {
        let Some(l) = self.leafing.take() else { return };
        self.remember(&l);
        tx.set_cursor(None);
        if l.slide.is_some() {
            tx.set_keep_awake(false);
        }
        // The page is as it was, and so is what was chosen on it; or the photo it ended on.
        let id = &l.item().id;
        let here = match self.page() {
            Page::Library(_) => id.clone(),
            Page::Detail(_) if !l.is_book() => format!("title:{id}"),
            Page::Detail(_) => "play".into(),
            _ => return,
        };
        tx.focus_when_shown(here, tx.focus_visible());
    }

    /// Tells the server how far the book was read, if that isn't known yet.
    fn remember(&mut self, l: &Leafing) {
        let Pages::Book { item, told, .. } = &l.pages else { return };
        if l.at + 1 == l.count && l.count > 1 {
            self.engine.send(Command::SetPlayed(item.id.clone(), true));
        } else if *told != l.at {
            self.engine.send(Command::KeepPlace(place(&item.id, l.at, l.count)));
        }
    }

    /// Before the window goes or somebody else takes over.
    pub(crate) fn remember_page(&mut self) {
        if let Some(l) = self.leafing.take() {
            self.remember(&l);
            self.leafing = Some(l);
        }
    }

    fn leaf_image(&self) -> Option<Image> {
        let l = self.leafing.as_ref()?;
        match &l.pages {
            Pages::Photos { .. } => {
                let wide = wanted(self.room.get(), self.density.get(), l.zoom);
                self.art.best(&self.engine, &l.photo(l.at, wide)?, self.frame.get())
            }
            Pages::Book { plates, .. } => plates.get(&l.at)?.image().cloned(),
        }
    }

    fn leaf_size(&self) -> Option<[u32; 2]> {
        self.leaf_image()?.size()
    }

    /// The pages around the open one. Drawn ones come in the size they are looked at in.
    fn fetch_plates(&mut self) {
        let (room, density) = (self.room.get(), self.density.get());
        let Some(l) = &mut self.leafing else { return };
        let Pages::Book { item, book, plates, .. } = &mut l.pages else { return };
        let Book::Pages(pages) = &**book else { return };
        plates.retain(|n, _| n.abs_diff(l.at) <= 3);
        // The open one first, then the next, and the one before.
        for n in [Some(l.at), Some(l.at + 1), l.at.checked_sub(1)].into_iter().flatten().filter(|n| *n < l.count) {
            let zoom = if n == l.at { l.zoom } else { 1.0 };
            let width = if pages.is_drawn() { (wanted(room, density, zoom) as u32).next_multiple_of(400) } else { 1 };
            let known = plates.entry(n).or_default();
            if known.asked < width {
                known.asked = width;
                self.engine.send(Command::Leaf(item.id.clone(), book.clone(), Leaf::Page(n, width)));
            }
        }
    }

    pub(crate) fn plate_arrived(&mut self, id: &str, n: usize, width: u32, sheet: Option<&Sheet>) -> bool {
        let Some(l) = self.leafing.as_mut().filter(|l| l.item().id == id) else { return false };
        let Pages::Book { plates, .. } = &mut l.pages else { return false };
        // A larger one may have been asked for meanwhile.
        let Some(plate) = plates.get_mut(&n).filter(|p| p.asked == width || p.ready.is_none()) else { return false };
        plate.arrive(&self.art, sheet);
        plate.missing
    }

    /// `by` pages on, or back. A slideshow starts over after the last.
    pub(crate) fn turn(&mut self, by: isize, round: bool, tx: &mut Tx) {
        let Some(l) = &self.leafing else { return };
        let to = l.at.saturating_add_signed(by).min(l.count - 1);
        let to = match (to == l.at, round) {
            (true, true) => 0,
            (true, false) if by > 0 && l.is_book() && l.count > 1 => {
                return self.say(tr("That was the last page.").into());
            }
            _ => to,
        };
        self.turn_to(to, tx);
    }

    pub(crate) fn turn_to(&mut self, to: usize, tx: &mut Tx) {
        let clock = self.clock;
        let slide = self.config.slide_seconds;
        let Some(l) = &mut self.leafing else { return };
        let way = to.cmp(&l.at);
        if way == Ordering::Equal {
            return;
        }
        l.at = to;
        l.turned = clock;
        l.pull = 0.0;
        if l.slide.is_some() {
            l.slide = Some(clock + slide);
        }
        let mut about = None;
        match &mut l.pages {
            Pages::Photos { roll, now, marks } => {
                (l.zoom, l.pan) = (1.0, (0.0, 0.0));
                if let Some(mut item) = roll.get(to) {
                    if let Some(known) = marks.get(&item.id) {
                        item.user_data = known.clone();
                    }
                    **now = item;
                }
                about = l.info.then(|| now.id.clone());
            }
            // An enlarged page starts where one starts to read, or ends where one stopped.
            Pages::Book { .. } => {
                let far = f32::MAX / 4.0;
                l.pan = if way == Ordering::Greater { (far, far) } else { (-far, -far) };
            }
        }
        if let Some(id) = about {
            self.engine.send(Command::Detail(id));
        }
        self.hold_leaf();
        self.fetch_plates();
        tx.animated();
        tx.wake_after(Duration::from_secs_f64(SETTLED));
    }

    fn hold_leaf(&mut self) {
        // A page that isn't here yet is most likely shaped like the one before it.
        let size = self.leaf_size().unwrap_or([1000, 1414]);
        let room = self.room.get();
        if let Some(l) = &mut self.leafing {
            l.hold(room, size);
        }
    }

    /// Enlarges by a factor, and keeps what is at a point of the window there.
    pub(crate) fn zoom_by(&mut self, factor: f32, at: Option<(f32, f32)>, tx: &mut Tx) {
        let room = self.room.get();
        let Some(l) = &mut self.leafing else { return };
        let to = (l.zoom * factor).clamp(1.0, LARGEST);
        let (x, y) = at.map_or((0.0, 0.0), |(x, y)| (x - room.w / 2.0, y - room.h / 2.0));
        let by = to / l.zoom;
        l.pan = (x - (x - l.pan.0) * by, y - (y - l.pan.1) * by);
        l.zoom = to;
        if to > 1.0 && l.slide.take().is_some() {
            tx.set_keep_awake(false);
        }
        self.hold_leaf();
        self.fetch_plates();
        self.show_leaf_controls(tx);
    }

    /// As wide as the window, for reading, or back to all of it.
    fn fit_width(&mut self, tx: &mut Tx) {
        let room = self.room.get();
        let Some(size) = self.leaf_size() else { return };
        let Some(l) = &self.leafing else { return };
        let whole = room.w / fitted(room, size).0;
        let factor = if l.zoom > 1.01 { 1.0 / l.zoom } else { whole };
        self.zoom_by(factor, Some((0.0, 0.0)), tx);
        tx.animated();
    }

    /// Whether there was anywhere to go.
    fn pan_by(&mut self, x: f32, y: f32) -> bool {
        let Some(l) = &mut self.leafing else { return false };
        let before = l.pan;
        l.pan = (before.0 + x, before.1 + y);
        self.hold_leaf();
        self.leafing.as_ref().is_some_and(|l| (l.pan.0 - before.0).abs() + (l.pan.1 - before.1).abs() > 1.0)
    }

    pub(crate) fn toggle_slides(&mut self, tx: &mut Tx) {
        let (clock, seconds) = (self.clock, self.config.slide_seconds);
        let Some(l) = self.leafing.as_mut().filter(|l| !l.is_book() && l.count > 1) else { return };
        l.slide = if l.slide.is_some() { None } else { Some(clock + seconds) };
        let on = l.slide.is_some();
        if on {
            (l.zoom, l.pan, l.info) = (1.0, (0.0, 0.0), false);
            l.until = clock + 0.8;
            tx.wake_after(Duration::from_secs_f64(0.8));
        }
        tx.set_keep_awake(on);
    }

    fn toggle_info(&mut self, tx: &mut Tx) {
        let Some(l) = self.leafing.as_mut().filter(|l| !l.is_book()) else { return };
        l.info = !l.info;
        let id = l.info.then(|| l.item().id.clone());
        if let Some(id) = id {
            // A list says little about each photo.
            self.engine.send(Command::Detail(id));
        }
        self.show_leaf_controls(tx);
    }

    fn love_leaf(&mut self) {
        if let Some(item) = self.leafing.as_ref().map(|l| l.item().clone()) {
            self.toggle_favorite(&item);
        }
    }

    /// Whether they were there already.
    fn show_leaf_controls(&mut self, tx: &mut Tx) -> bool {
        let until = self.clock + CONTROLS;
        let Some(l) = &mut self.leafing else { return true };
        l.until = until;
        let shown = std::mem::replace(&mut l.controls, true);
        if !shown {
            tx.set_cursor(None);
        }
        tx.wake_after(Duration::from_secs_f64(CONTROLS));
        shown
    }

    pub(crate) fn follow_leaf(&mut self, tx: &mut Tx) -> bool {
        let (clock, room, density) = (self.clock, self.room.get(), self.density.get());
        let Some(l) = &mut self.leafing else { return false };
        let mut changed = false;
        if l.controls && !l.info {
            if clock >= l.until {
                l.controls = false;
                tx.set_cursor(Some(Cursor::Hidden));
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64(l.until - clock));
            }
        }
        if let Some(at) = l.slide {
            let next = (l.at + 1) % l.count;
            let here = l.photo(next, wanted(room, density, 1.0)).is_none_or(|i| self.art.is_settled(&i));
            if clock >= at && (here || clock >= at + PATIENCE) {
                self.turn(1, true, tx);
                return true;
            }
            tx.wake_after(Duration::from_secs_f64((at - clock).max(0.2)));
            return changed;
        }
        if let Pages::Book { item, plates, told, .. } = &mut l.pages {
            for (n, plate) in plates.iter_mut() {
                changed |= plate.poll() && *n == l.at;
            }
            if *told != l.at {
                if clock >= l.turned + SETTLED {
                    *told = l.at;
                    self.engine.send(Command::KeepPlace(place(&item.id, l.at, l.count)));
                } else {
                    tx.wake_after(Duration::from_secs_f64(l.turned + SETTLED - clock));
                }
            }
            // The window may have grown, or a page turned out to be of another shape.
            self.fetch_plates();
            if changed {
                self.hold_leaf();
            }
        }
        changed
    }

    // ---- Keys, controller and mouse ----

    pub(crate) fn on_leaf_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(l) = &self.leafing else { return false };
        let (book, enlarged, count) = (l.is_book(), l.zoom > 1.0, l.count);
        let free = !(tx.focus_visible() && l.controls && tx.focused().is_some());
        match &event.key {
            Key::Escape | Key::BrowserBack | Key::Backspace => self.close_leaf(tx),
            Key::Left | Key::Right if free => {
                let on = event.key == Key::Right;
                if !(enlarged && self.pan_by(if on { -STEP } else { STEP }, 0.0)) {
                    self.turn(if on { 1 } else { -1 }, false, tx);
                }
                tx.animated();
            }
            Key::Up | Key::Down if enlarged && free => {
                self.pan_by(0.0, if event.key == Key::Down { -STEP } else { STEP });
                tx.animated();
            }
            Key::PageUp => self.turn(-1, false, tx),
            Key::PageDown => self.turn(1, false, tx),
            Key::Home => self.turn_to(0, tx),
            Key::End => self.turn_to(count - 1, tx),
            Key::Up | Key::Down | Key::Enter if free => {
                self.show_leaf_controls(tx);
                tx.focus_when_shown("leaf-next", true);
            }
            Key::Left | Key::Right | Key::Up | Key::Down => drop(self.show_leaf_controls(tx)),
            Key::Function(11) => tx.toggle_full_screen(),
            Key::Text(t) => match t.to_lowercase().as_str() {
                // Down the page first, then on to the next, as in a browser.
                " " if book => {
                    let down = self.room.get().h * 0.85;
                    if !(enlarged && self.pan_by(0.0, -down)) {
                        self.turn(1, false, tx);
                    }
                    tx.animated();
                }
                " " => self.toggle_slides(tx),
                "+" | "=" => self.zoom_by(1.4, None, tx),
                "-" => self.zoom_by(1.0 / 1.4, None, tx),
                "0" if !book => self.zoom_by(0.0, None, tx),
                "w" => self.fit_width(tx),
                "d" | "i" => self.toggle_info(tx),
                "h" => self.love_leaf(),
                "f" => tx.toggle_full_screen(),
                digit if book && digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                    let tenths = usize::from(digit.as_bytes()[0] - b'0');
                    self.turn_to((count - 1) * tenths / 10, tx);
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Whether the viewer has a use for a button that means something else elsewhere.
    pub(crate) fn on_leaf_pad(&mut self, pad: Pad, tx: &mut Tx) -> bool {
        let book = self.leafing.as_ref().is_some_and(Leafing::is_book);
        match pad {
            // A book is long, and one page at a time is what left and right are for.
            Pad::LeftShoulder => self.turn(if book { -10 } else { -1 }, false, tx),
            Pad::RightShoulder => self.turn(if book { 10 } else { 1 }, false, tx),
            Pad::LeftTrigger => self.zoom_by(1.0 / 1.4, None, tx),
            Pad::RightTrigger => self.zoom_by(1.4, None, tx),
            Pad::West => self.love_leaf(),
            Pad::North if book => self.fit_width(tx),
            Pad::North => self.toggle_info(tx),
            Pad::Start if !book => self.toggle_slides(tx),
            Pad::LookUp | Pad::LookDown | Pad::LookLeft | Pad::LookRight => {
                self.pan_by(
                    f32::from(i8::from(pad == Pad::LookLeft) - i8::from(pad == Pad::LookRight)) * STEP * 0.6,
                    f32::from(i8::from(pad == Pad::LookUp) - i8::from(pad == Pad::LookDown)) * STEP * 0.6,
                );
                tx.animated();
            }
            _ => return false,
        }
        true
    }

    fn drag_leaf(&mut self, d: &rune::Drag, tx: &mut Tx) {
        let room = self.room.get();
        let Some(l) = &mut self.leafing else { return };
        let still = d.dx.abs() + d.dy.abs() < 5.0;
        match d.phase {
            rune::Phase::Down => l.held = l.pan,
            rune::Phase::Move if l.zoom > 1.0 => {
                l.pan = (l.held.0 + d.dx, l.held.1 + d.dy);
                self.hold_leaf();
            }
            rune::Phase::Move => l.pull = if still { 0.0 } else { d.dx },
            rune::Phase::Up => {
                let pulled = std::mem::take(&mut l.pull);
                if d.escaped || d.cancelled {
                    return;
                }
                let (book, enlarged) = (l.is_book(), l.zoom > 1.0);
                if !still {
                    if !enlarged && pulled.abs() > (room.w * 0.12).min(110.0) {
                        self.turn(if pulled < 0.0 { 1 } else { -1 }, false, tx);
                    }
                    tx.animated();
                } else if book && !enlarged && d.x < room.w * 0.3 {
                    self.turn(-1, false, tx);
                } else if book && !enlarged && d.x > room.w * 0.7 {
                    self.turn(1, false, tx);
                } else if d.clicks == 2 {
                    self.zoom_by(if enlarged { 0.0 } else { 2.5 }, Some((d.x, d.y)), tx);
                    tx.animated();
                } else if l.controls {
                    (l.until, l.info) = (0.0, false);
                } else {
                    self.show_leaf_controls(tx);
                }
            }
        }
    }
}

fn place(id: &str, at: usize, count: usize) -> Place {
    Place { item: id.into(), ticks: at as i64 * TICKS, share: at as f32 / count.max(1) as f32 }
}

pub(crate) fn view(s: &Ui, room: Room, l: &Leafing, full: bool) -> El {
    let image = s.leaf_image();
    // Those beside it, so that turning the page shows it at once.
    if let Pages::Photos { .. } = l.pages {
        let wide = wanted(room, s.density.get(), 1.0);
        for n in [(l.at + 1) % l.count, l.at.saturating_sub(1)] {
            if let Some(i) = l.photo(n, wide).filter(|_| n != l.at) {
                s.art.get(&s.engine, &i, s.frame.get());
            }
        }
    }
    let hands = el()
        .key("leaf-hands")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .on_drag(|s: &mut Ui, d, tx| s.drag_leaf(d, tx));
    let mut out = el()
        .key("leaf")
        .role("img")
        .label(name(l))
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0))
        .on_pointer_move_local(|s: &mut Ui, _, tx| {
            if s.show_leaf_controls(tx) {
                tx.live_only();
            }
        })
        .on_wheel(|s: &mut Ui, e, tx| {
            let book = s.leafing.as_ref().is_some_and(Leafing::is_book);
            if book && !e.mods.ctrl {
                let far = if e.notch { e.dy.signum() * 140.0 } else { e.dy };
                if !s.pan_by(e.dx, far) && e.notch {
                    s.turn(if e.dy < 0.0 { 1 } else { -1 }, false, tx);
                }
            } else {
                s.zoom_by((e.dy * 0.0025).clamp(-0.3, 0.3).exp(), Some((e.x, e.y)), tx);
            }
            true
        })
        .on_magnify(|s: &mut Ui, e, tx| {
            s.zoom_by(1.0 + e.delta, Some((e.x, e.y)), tx);
            true
        })
        .on_key_preview(|s: &mut Ui, e, tx| {
            // After a click on a button these still mean the picture, not the button.
            let ours = matches!(&e.key, Key::Left | Key::Right | Key::Up | Key::Down)
                || matches!(&e.key, Key::Text(t) if t == " ");
            ours && !tx.focus_visible() && s.on_leaf_key(e, tx)
        });
    let missing = match &l.pages {
        Pages::Photos { .. } => {
            let wide = wanted(room, s.density.get(), 1.0);
            l.photo(l.at, wide).is_none_or(|i| s.art.is_settled(&i))
        }
        Pages::Book { plates, .. } => plates.get(&l.at).is_some_and(|p| p.missing),
    };
    if let Some((image, size)) = image.and_then(|i| Some((i.clone(), i.size()?))) {
        let [x, y, w, h] = l.frame(room, size);
        out = out.child(
            el().key(format!("leaf-{}-{}", l.item().id, l.at))
                .pin(Some(x), Some(y), None, None)
                .size(w, h)
                .transition(Transition::opacity())
                .pixels_fit(image.pixels(), SurfaceFit::Fill),
        );
    } else {
        let what = match (missing, s.network) {
            (false, _) => tr("Loading"),
            (true, Network::Offline) if !l.is_book() => {
                tr("This photo isn't stored on this computer, and the server can't be reached.")
            }
            (true, _) => tr("This one can't be shown."),
        };
        let what = text(what).font(font::BODY).color(white(0.7)).max_w(room.w - 60.0).wrap();
        out = out.child(el().pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h).center().child(what));
    }
    out = out.child(hands);
    if l.controls || l.info {
        out = out.child(top(s, room, l, full)).children(bottom(room, l));
    }
    out.children(l.info.then(|| about(room, l.item())))
}

fn name(l: &Leafing) -> String {
    let (n, all) = (l.at + 1, l.count);
    match &l.pages {
        Pages::Photos { .. } => trf!("{name}, {n} of {all}", name = l.item().name, n = n, all = all),
        Pages::Book { .. } => trf!("{name}, page {n} of {all}", name = l.item().name, n = n, all = all),
    }
}

fn top(s: &Ui, room: Room, l: &Leafing, full: bool) -> El {
    let (book, item) = (l.is_book(), l.item());
    let small = |key: &str, glyph: &'static Icon, label: &str| control(key, glyph, label, 42.0);
    let mut buttons = Vec::new();
    if !book && l.count > 1 {
        let (glyph, label) =
            if l.slide.is_some() { (&PAUSE, tr("Stop the slideshow")) } else { (&SLIDES, tr("Slideshow")) };
        buttons.push(small("leaf-slides", glyph, label).on_press(|s: &mut Ui, tx: &mut Tx| s.toggle_slides(tx)));
    }
    buttons.push(
        small("leaf-smaller", &ZOOM_OUT, tr("Smaller"))
            .on_press(|s: &mut Ui, tx: &mut Tx| s.zoom_by(1.0 / 1.4, None, tx)),
    );
    buttons.push(
        small("leaf-larger", &ZOOM_IN, tr("Larger")).on_press(|s: &mut Ui, tx: &mut Tx| s.zoom_by(1.4, None, tx)),
    );
    if book {
        buttons.push(
            small("leaf-width", &WIDTH, tr("As wide as the window"))
                .on_press(|s: &mut Ui, tx: &mut Tx| s.fit_width(tx)),
        );
    } else {
        buttons.push(
            small("leaf-info", &INFO, tr("About this photo")).on_press(|s: &mut Ui, tx: &mut Tx| s.toggle_info(tx)),
        );
    }
    let loved = item.user_data.is_favorite;
    let (glyph, label) =
        if loved { (&HEART_FULL, tr("Remove from favourites")) } else { (&HEART, tr("Add to favourites")) };
    buttons.push(small("leaf-favorite", glyph, label).on_press(|s: &mut Ui| s.love_leaf()));
    let (glyph, label) = if full { (&WINDOWED, tr("Leave full screen")) } else { (&FULL, tr("Full screen")) };
    buttons.push(small("leaf-full", glyph, label).on_press(|_: &mut Ui, tx: &mut Tx| tx.toggle_full_screen()));
    let _ = s;
    let buttons = row().gap(2.0).children(buttons);
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(item.name.clone()).font(font::HEADING).color(white(1.0)).truncate())
        .child(text(trf!("{n} of {all}", n = l.at + 1, all = l.count)).font(font::TIME).color(white(0.7)).truncate());
    let close = control("leaf-close", &BACK, tr("Close"), 46.0).on_press(|s: &mut Ui, tx: &mut Tx| s.close_leaf(tx));
    let head = row().w(room.w - room.gutter * 2.0).gap(12.0).items_center().child(close).child(names);
    let bar = col()
        .key("leaf-top")
        .pin(Some(0.0), Some(0.0), None, None)
        .w(room.w)
        .px(room.gutter)
        .pt(18.0)
        .pb(46.0)
        .gap(6.0)
        .linear_gradient(PI, [(0.0, Color::srgb(0).alpha(0.72)), (1.0, Color::srgb(0).alpha(0.0))])
        .transition(Transition::opacity());
    if room.w < 640.0 {
        bar.child(head).child(row().justify_center().child(buttons))
    } else {
        bar.child(head.child(buttons))
    }
}

/// Back and on, and for a book how far along it is.
fn bottom(room: Room, l: &Leafing) -> Option<El> {
    if l.count < 2 {
        return None;
    }
    let step = |key: &str, glyph: &'static Icon, label: &str, by: isize, can: bool| {
        let button = control(key, glyph, label, 50.0).fill(Color::srgb(0).alpha(0.45));
        if can {
            button.on_press(move |s: &mut Ui, tx: &mut Tx| s.turn(by, false, tx))
        } else {
            button.disabled(true).opacity(0.3)
        }
    };
    let back = step("leaf-back", &LEFT, tr("Previous"), -1, l.at > 0);
    let on = step("leaf-next", &RIGHT, tr("Next"), 1, l.at + 1 < l.count);
    let line = l.is_book().then(|| {
        let wide = (room.w - room.gutter * 2.0 - 124.0).max(80.0);
        let part = l.at as f32 / (l.count - 1) as f32;
        row()
            .key("leaf-line")
            .role("slider")
            .label(tr("Page"))
            .size(wide, 40.0)
            .items_center()
            .cursor(Cursor::Pointer)
            .on_drag(|s: &mut Ui, d, tx| {
                let Some(l) = &s.leafing else { return };
                let to = ((d.x / d.w.max(1.0)).clamp(0.0, 1.0) * (l.count - 1) as f32).round() as usize;
                s.turn_to(to, tx);
                s.show_leaf_controls(tx);
            })
            .child(
                el().size(wide, 5.0)
                    .radius(2.5)
                    .fill(white(0.3))
                    .child(el().size((wide * part).max(5.0), 5.0).radius(2.5).fill(white(1.0))),
            )
    });
    Some(
        row()
            .key("leaf-bottom")
            .pin(Some(0.0), None, None, Some(0.0))
            .w(room.w)
            .px(room.gutter)
            .pt(40.0)
            .pb(18.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .linear_gradient(PI, [(0.0, Color::srgb(0).alpha(0.0)), (1.0, Color::srgb(0).alpha(0.6))])
            .transition(Transition::opacity())
            .child(back)
            .children(line)
            .child(on),
    )
}

/// What the camera wrote down.
fn about(room: Room, item: &Item) -> El {
    let mut lines: Vec<(&str, String)> = Vec::new();
    let taken = item.premiere_date.as_deref().and_then(format::moment);
    lines.extend(taken.map(|t| (tr("Taken"), format::day_and_time(t))));
    if let (Some(w), Some(h)) = (item.width, item.height) {
        lines.push((tr("Size"), trf!("{w} × {h} pixels", w = w, h = h)));
    }
    let camera = camera(item);
    lines.extend((!camera.is_empty()).then_some((tr("Camera"), camera)));
    let settings = exposure(item);
    lines.extend((!settings.is_empty()).then(|| (tr("Exposure"), settings.join("   "))));
    lines.extend((!item.genres.is_empty()).then(|| (tr("Tags"), item.genres.join(", "))));
    let w = (room.w - 32.0).min(330.0);
    let line = |(what, how): (&str, String)| {
        col()
            .gap(2.0)
            .child(text(what.to_owned()).font(font::META).color(white(0.6)))
            .child(text(how).font(font::BODY).color(white(1.0)).max_w(w - 40.0).wrap())
    };
    let about = item.overview.as_deref().filter(|o| !o.is_empty());
    let side = if room.w < 640.0 { Some(16.0) } else { None };
    col()
        .key("leaf-about")
        .role("group")
        .label(tr("About this photo"))
        .pin(side, None, side.is_none().then_some(room.gutter), Some(84.0))
        .w(w)
        .padding(20.0)
        .gap(13.0)
        .radius(16.0)
        .fill(Color::srgb(0x15171C).alpha(0.94))
        .border(1.0, white(0.12))
        .transition(Transition::opacity())
        .child(text(item.name.clone()).font(font::HEADING).color(white(1.0)).max_w(w - 40.0).wrap())
        .children(
            about.map(|o| text(o.to_owned()).font(font::BODY).color(white(0.8)).max_w(w - 40.0).wrap().max_lines(6)),
        )
        .children(lines.into_iter().map(line))
}

/// The maker's name, unless the model already says it.
fn camera(item: &Item) -> String {
    let (make, model) =
        (item.camera_make.as_deref().unwrap_or_default(), item.camera_model.as_deref().unwrap_or_default());
    let (make, model) = (make.trim(), model.trim());
    let first = make.split_whitespace().next().unwrap_or_default();
    if model.to_lowercase().starts_with(&first.to_lowercase()) {
        model.into()
    } else {
        format!("{make} {model}").trim().into()
    }
}

/// `1/250 s`, `f/2.8`, `ISO 200`, `35 mm`, as far as they are known.
fn exposure(item: &Item) -> Vec<String> {
    let time = item
        .exposure_time
        .filter(|t| *t > 0.0)
        .map(|t| if t < 0.4 { format!("1/{:.0} s", 1.0 / t) } else { format!("{} s", (t * 10.0).round() / 10.0) });
    let aperture = item.aperture.filter(|a| *a > 0.0).map(|a| format!("f/{}", (a * 10.0).round() / 10.0));
    let iso = item.iso_speed_rating.filter(|i| *i > 0).map(|i| trf!("ISO {i}", i = i));
    let length = item.focal_length.filter(|l| *l > 0.0).map(|l| format!("{l:.0} mm"));
    [time, aperture, iso, length].into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_camera_says_reads_naturally() {
        let item = Item {
            camera_make: Some("NIKON CORPORATION".into()),
            camera_model: Some("NIKON D750".into()),
            exposure_time: Some(0.004),
            aperture: Some(2.8000000001),
            iso_speed_rating: Some(200),
            focal_length: Some(35.0),
            ..Item::default()
        };
        assert_eq!(camera(&item), "NIKON D750");
        assert_eq!(exposure(&item), ["1/250 s", "f/2.8", "ISO 200", "35 mm"]);
        let phone =
            Item { camera_make: Some("Apple".into()), camera_model: Some("iPhone 15".into()), ..Item::default() };
        assert_eq!(camera(&phone), "Apple iPhone 15");
        assert!(camera(&Item::default()).is_empty() && exposure(&Item::default()).is_empty());
    }
}
