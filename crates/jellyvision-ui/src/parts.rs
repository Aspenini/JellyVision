//! The pieces pages are built from.

use crate::art;
use crate::format;
use crate::icons::*;
use crate::state::{Page, Ui};
use crate::theme::{Theme, font};
use jellyvision_core::{Card, ImageRef, Item, ItemKind};
use rune::{Cursor, El, Icon, Key, PointerButton, SurfaceFit, Transition, Tx, col, el, icon, row, text};
use std::borrow::Cow;

/// The buttons on a mouse's side turn pages, as in a browser.
pub(crate) fn side_turns(_: &mut Ui, button: PointerButton, tx: &mut Tx) -> bool {
    let key = match button {
        PointerButton::Back => Key::BrowserBack,
        PointerButton::Forward => Key::BrowserForward,
        _ => return false,
    };
    tx.send_key(key.into());
    true
}

/// In a dialog, back only leads out of the dialog.
pub(crate) fn side_closes(_: &mut Ui, button: PointerButton, tx: &mut Tx) -> bool {
    if button == PointerButton::Back {
        tx.send_key(Key::Escape.into());
    }
    matches!(button, PointerButton::Back | PointerButton::Forward)
}

pub(crate) const RADIUS: f32 = 10.0;
pub(crate) const GAP: f32 = 18.0;
/// Room around cards in a row, so one that grows or wears a focus ring isn't cut off.
const ROOM: f32 = 14.0;

/// Measurements that depend on the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub w: f32,
    pub h: f32,
    /// Width of the rail, zero where it lies along the bottom instead.
    pub rail: f32,
    pub gutter: f32,
    /// Height of the bar for music, zero without any.
    pub bar: f32,
}

impl Room {
    pub fn new((w, h): (f32, f32)) -> Self {
        let rail = if w < 720.0 { 0.0 } else { 92.0 };
        let gutter = if w < 720.0 { 20.0 } else { (w * 0.03).clamp(28.0, 72.0) };
        Self { w, h, rail, gutter, bar: 0.0 }
    }

    pub fn narrow(self) -> bool {
        self.rail == 0.0
    }

    pub fn left(self) -> f32 {
        self.rail + if self.narrow() { self.gutter } else { self.gutter * 0.5 }
    }

    /// Width between the margins.
    pub fn content(self) -> f32 {
        self.w - self.left() - self.gutter
    }

    /// Room to leave under a page's last line.
    pub fn foot(self) -> f32 {
        let (plain, under_bar) = if self.narrow() { (96.0_f32, 84.0) } else { (56.0, 12.0) };
        if self.bar > 0.0 { self.bar + under_bar } else { plain }
    }

    pub fn poster(self) -> f32 {
        (self.w * 0.105).clamp(118.0, 210.0)
    }

    /// Columns, width and height of a grid of posters.
    pub fn posters(self) -> (usize, f32, f32) {
        let cols = (((self.content() + GAP) / (self.poster() + GAP)).floor() as usize).max(2);
        let w = ((self.content() - GAP * (cols - 1) as f32) / cols as f32).floor();
        (cols, w, (w * 1.5).round())
    }

    pub fn wide(self) -> f32 {
        (self.w * 0.21).clamp(210.0, 400.0)
    }
}

pub(crate) fn picture(s: &Ui, image: Option<&ImageRef>, w: f32, h: f32, kind: ItemKind) -> El {
    let t = &s.theme;
    let frame = el().size(w, h).clip_rounded(RADIUS).fill(t.raised);
    let Some(image) = image else {
        return frame.center().child(icon(kind_icon(kind), 34.0).color(t.faint));
    };
    match s.art.get(&s.engine, image, s.frame.get()) {
        Some(ready) => {
            // Channels have logos, in all shapes, and cutting pieces off makes them unreadable.
            let fit = if kind == ItemKind::TvChannel { SurfaceFit::Fit } else { SurfaceFit::Fill };
            let whole = el().key("picture").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
            frame.child(whole.pixels_fit(ready.pixels(), fit))
        }
        None => frame,
    }
}

/// How high a cover is: those of music and of playlists are square.
pub(crate) fn cover_height(kind: ItemKind, w: f32) -> f32 {
    if kind.is_music() || kind == ItemKind::Playlist { w } else { (w * 1.5).round() }
}

fn kind_icon(kind: ItemKind) -> &'static Icon {
    match kind {
        ItemKind::Series | ItemKind::Season | ItemKind::Episode => &SERIES,
        ItemKind::Person | ItemKind::MusicArtist => &PERSON,
        ItemKind::MusicAlbum | ItemKind::Audio => &MUSIC,
        ItemKind::Playlist => &PLAYLIST,
        ItemKind::TvChannel | ItemKind::Program => &LIVE,
        ItemKind::Movie | ItemKind::Video | ItemKind::MusicVideo => &FILM,
        _ => &FOLDER,
    }
}

/// One card: a picture with a line or two under it.
pub(crate) struct Tile<'a> {
    pub image: Option<ImageRef>,
    pub kind: ItemKind,
    pub title: &'a str,
    pub detail: Cow<'a, str>,
    pub progress: f32,
    pub played: bool,
    pub favorite: bool,
    pub unplayed: Option<i32>,
    pub current: bool,
}

impl<'a> Tile<'a> {
    pub fn poster(s: &Ui, item: &'a Item, w: f32) -> Self {
        let detail = match item.kind {
            ItemKind::Episode => format::episode_number(item).unwrap_or_default(),
            ItemKind::MusicAlbum | ItemKind::Audio => format::artists(item),
            _ => item.production_year.map(|y| y.to_string()).unwrap_or_default(),
        };
        Self::new(item, art::poster_of(item, w * s.density.get()), format::title(item), detail.into())
    }

    /// For Continue Watching and Next Up: the series first, then which episode and what's left.
    pub fn wide(s: &Ui, item: &'a Item, w: f32) -> Self {
        let parts = [format::episode_number(item), format::left(item).or(item.runtime_seconds().map(format::runtime))];
        let detail = parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        Self::new(item, art::wide_of(item, w * s.density.get()), format::title(item), detail.into())
    }

    /// For a series' own page, where the episode's name is what matters.
    pub fn episode(s: &Ui, item: &'a Item, w: f32) -> Self {
        let number = item.index_number.map(|n| format!("Episode {n}"));
        let length = format::left(item).or(item.runtime_seconds().map(format::runtime));
        let detail = [number, length].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        Self::new(item, art::wide_of(item, w * s.density.get()), &item.name, detail.into())
    }

    pub fn extra(s: &Ui, item: &'a Item, w: f32) -> Self {
        let length = item.runtime_seconds().map(format::clock);
        let detail = [Some(format::extra(item).to_owned()), length].into_iter().flatten().collect::<Vec<_>>();
        Self::new(item, art::wide_of(item, w * s.density.get()), &item.name, detail.join("  ·  ").into())
    }

    pub fn card(s: &Ui, card: &'a Card, w: f32) -> Self {
        Self {
            image: art::poster(&card.id, card.poster.as_deref(), w * s.density.get()),
            kind: card.kind,
            title: &card.name,
            detail: match &card.music {
                Some(music) => music.artist.as_str().into(),
                None => card.year.map(|y| y.to_string()).unwrap_or_default().into(),
            },
            progress: card.progress,
            played: card.played && !card.kind.is_music(),
            favorite: card.favorite,
            unplayed: card.unplayed.filter(|_| !card.kind.is_music()),
            current: false,
        }
    }

    fn new(item: &'a Item, image: Option<ImageRef>, title: &'a str, detail: Cow<'a, str>) -> Self {
        Self {
            image,
            kind: item.kind,
            title,
            detail,
            progress: item.progress(),
            // Having heard a song once says little.
            played: item.user_data.played && !item.kind.is_music(),
            favorite: item.user_data.is_favorite,
            unplayed: item.user_data.unplayed_item_count.filter(|_| !item.kind.is_music()),
            current: false,
        }
    }

    pub fn build(self, s: &Ui, w: f32, h: f32) -> El {
        let t = s.theme;
        let mut art = picture(s, self.image.as_ref(), w, h, self.kind);
        let mark = |child: El| {
            row().h(24.0).min_w(24.0).px(5.0).center().radius(12.0).fill(rune::Color::srgba(0x0000_00B8)).child(child)
        };
        let white = rune::Color::srgb(0xFFFFFF);
        let mut marks = row().pin(None, Some(8.0), Some(8.0), None).gap(5.0);
        if self.favorite {
            marks = marks.child(mark(icon(&HEART_FULL, 13.0).color(white)).label("Favourite"));
        }
        if self.played {
            marks = marks.child(mark(icon(&CHECK, 15.0).color(white)).label("Watched"));
        } else if let Some(n) = self.unplayed.filter(|n| *n > 0) {
            marks =
                marks.child(mark(text(n.to_string()).font(font::META).color(white)).label(format!("{n} unwatched")));
        }
        art = art.child(marks);
        if self.progress > 0.0 {
            art = art.child(progress_bar(self.progress, w - 16.0).pin(Some(8.0), None, None, Some(8.0)));
        }
        if self.current {
            art = art.border(2.5, t.accent);
        }
        let label =
            if self.detail.is_empty() { self.title.to_owned() } else { format!("{}, {}", self.title, self.detail) };
        col()
            .w(w)
            .gap(9.0)
            .role("button")
            .label(label)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .radius(RADIUS)
            .focus_ring(3.0, 4.0, t.accent)
            .hover_scale(1.03)
            .press_scale(0.975)
            .child(art)
            .child(
                col()
                    .gap(2.0)
                    .w(w)
                    .child(text(self.title.to_owned()).font(font::CARD).color(t.text).max_w(w).truncate())
                    .child(text(self.detail.into_owned()).font(font::META).color(t.faint).max_w(w).truncate()),
            )
    }
}

/// Height of the two lines under a card's picture, the gap above them included.
pub(crate) const CAPTION: f32 = 9.0 + 17.5 + 2.0 + 16.5;

pub(crate) fn progress_bar(progress: f32, w: f32) -> El {
    // Over a picture, so it keeps its own colours in every theme.
    let white = rune::Color::srgb(0xFFFFFF);
    el().size(w, 4.0)
        .radius(2.0)
        .fill(white.alpha(0.35))
        .child(el().size((w * progress).max(4.0), 4.0).radius(2.0).fill(white))
}

/// For a mouse without a sideways wheel: a windowful back and on along a shelf. Keys and
/// controllers move from card to card, so to them these aren't there.
pub(crate) fn arrows(s: &Ui, room: Room, key: &str, count: usize, w: f32) -> Option<El> {
    let t = &s.theme;
    let long = count as f32 * (w + GAP) - GAP > room.w - room.left() - room.gutter;
    // Whole cards, and one of those already seen to keep one's place by.
    let step = (((room.content() / (w + GAP)).floor() - 1.0).max(1.0)) * (w + GAP);
    let arrow = |name: &str, glyph, label: &str, by: f32| {
        let row_key = format!("scroll-{key}");
        row()
            .key(format!("{name}-{key}"))
            .label(label.to_owned())
            .size(32.0, 32.0)
            .center()
            .radius(16.0)
            .hover(t.text.alpha(0.12))
            .press_scale(0.92)
            .cursor(Cursor::Pointer)
            .on_press(move |_: &mut Ui, tx: &mut Tx| {
                let key = row_key.clone();
                tx.read_scroll_offset(row_key.clone(), move |_: &mut Ui, at, tx| {
                    if let Some(at) = at {
                        tx.scroll_to(key, (at.offset[0] + by).clamp(0.0, at.max[0]), 0.0);
                    }
                });
            })
            .focusable(false)
            .a11y_hidden()
            .child(icon(glyph, 20.0).color(t.soft))
    };
    long.then(|| {
        row().gap(2.0).child(arrow("shelf-back", &LEFT, "Back", -step)).child(arrow("shelf-on", &RIGHT, "On", step))
    })
}

/// A titled, sideways-scrolling row of cards. Only the ones near the screen exist.
#[allow(clippy::too_many_arguments)]
pub(crate) fn shelf(
    s: &Ui,
    room: Room,
    key: &str,
    title: Option<(&str, Option<Page>)>,
    count: usize,
    (w, h): (f32, f32),
    card_key: impl for<'a> Fn(&'a Ui, usize) -> Cow<'a, str> + 'static,
    build: impl Fn(&Ui, usize) -> El + 'static,
) -> El {
    let t = &s.theme;
    let mut out = col().key(format!("shelf-{key}")).w_full();
    if let Some((title, page)) = title {
        let mut heading = row().items_center().gap(8.0).child(text(title.to_owned()).font(font::HEADING).color(t.text));
        if let Some(page) = page {
            heading = heading
                .key(format!("more-{key}"))
                .child(text("See all").font(font::META).color(t.accent))
                .role("link")
                .label(format!("See all of {title}"))
                .focusable(true)
                .radius(6.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.go(page.clone(), tx));
        }
        out = out.child(
            row()
                .w_full()
                .h(32.0)
                .pl(room.left())
                .pr(room.gutter)
                .justify_between()
                .items_center()
                .child(heading)
                .children(arrows(s, room, key, count, w)),
        );
    }
    out.child(
        row().key(format!("scroll-{key}")).w_full().scroll_x().scroll_margin(room.left()).child(
            row()
                .key(format!("cards-{key}"))
                .h(h + ROOM * 2.0)
                .py(ROOM)
                .pl(room.left())
                .pr(room.gutter)
                .gap(GAP)
                .virtual_cols(count, w, card_key, build)
                .virtual_overscan(0.6, 1.0),
        ),
    )
}

pub(crate) fn button(s: &Ui, key: &str, glyph: Option<&'static Icon>, label: impl Into<String>, primary: bool) -> El {
    let t = &s.theme;
    let label = label.into();
    let (fill, ink) = if primary { (t.accent, t.on_accent) } else { (t.text.alpha(0.12), t.text) };
    let mut out = row()
        .key(key.to_owned())
        .role("button")
        .label(label.clone())
        .h(46.0)
        .px(20.0)
        .gap(9.0)
        .items_center()
        .justify_center()
        .radius(23.0)
        .fill(fill)
        .hover(t.text.alpha(0.1))
        .press_scale(0.97)
        .focusable(true)
        .cursor(Cursor::Pointer);
    if let Some(glyph) = glyph {
        out = out.child(icon(glyph, 19.0).color(ink));
    }
    out.child(text(label).font(font::BUTTON).color(ink))
}

/// A round button that is only an icon. `on` lights it up.
pub(crate) fn round(s: &Ui, key: &str, glyph: &'static Icon, label: &str, on: bool) -> El {
    let t = &s.theme;
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .size(46.0, 46.0)
        .center()
        .radius(23.0)
        .fill(t.text.alpha(0.12))
        .hover(t.text.alpha(0.1))
        .press_scale(0.94)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .child(icon(glyph, 21.0).color(if on { t.accent } else { t.text }))
}

/// A few choices of which one holds.
pub(crate) fn choices<T: Copy + PartialEq + 'static>(
    s: &Ui,
    key: &str,
    label: &str,
    options: &[(T, &str)],
    chosen: T,
    choose: impl Fn(&mut Ui, T, &mut Tx) + Clone + 'static,
) -> El {
    let t = &s.theme;
    row().key(key.to_owned()).role("radiogroup").label(label.to_owned()).gap(6.0).flex_wrap().children(
        options.iter().map(|&(value, name)| {
            let (on, choose) = (value == chosen, choose.clone());
            row()
                .key(format!("{key}-{name}"))
                .role("radio")
                .checked(on)
                .label(name.to_owned())
                .h(38.0)
                .px(15.0)
                .center()
                .radius(19.0)
                .fill(if on { t.text } else { t.text.alpha(0.08) })
                .hover(t.text.alpha(0.08))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui, tx: &mut Tx| choose(s, value, tx))
                .child(text(name.to_owned()).font(font::META).color(if on { t.bg } else { t.text }))
        }),
    )
}

/// Things that are each on or off by themselves.
pub(crate) fn toggles(
    s: &Ui,
    key: &str,
    label: &str,
    options: &[(&'static str, &str)],
    on: &[String],
    toggle: fn(&mut Ui, &'static str),
) -> El {
    let t = &s.theme;
    row().key(key.to_owned()).role("group").label(label.to_owned()).gap(6.0).flex_wrap().children(options.iter().map(
        |&(value, name)| {
            let on = on.iter().any(|o| o == value);
            row()
                .key(format!("{key}-{name}"))
                .role("checkbox")
                .checked(on)
                .label(name.to_owned())
                .h(38.0)
                .px(15.0)
                .gap(7.0)
                .center()
                .radius(19.0)
                .fill(if on { t.text } else { t.text.alpha(0.08) })
                .hover(t.text.alpha(0.08))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui| toggle(s, value))
                .children(on.then(|| icon(&CHECK, 14.0).color(t.bg)))
                .child(text(name.to_owned()).font(font::META).color(if on { t.bg } else { t.text }))
        },
    ))
}

/// A row of facts with a little space between them.
pub(crate) fn facts(t: &Theme, facts: Vec<String>) -> El {
    row()
        .gap(14.0)
        .flex_wrap()
        .items_center()
        .children(facts.into_iter().map(|f| text(f).font(font::META).color(t.soft)))
}

/// The scenery behind a page: a wide picture that melts into the background.
pub(crate) fn scenery(s: &Ui, room: Room, item: Option<&Item>) -> El {
    let t = &s.theme;
    let h = room.h * 0.9;
    let layer = el().key("scenery").pin(Some(0.0), Some(0.0), None, None).size(room.w, h).a11y_hidden().inert();
    let Some(item) = item else { return layer };
    let ready = s.scenery_image(item).and_then(|i| s.art.get(&s.engine, &i, s.frame.get()));
    let Some(ready) = ready else { return layer };
    layer
        .live_opacity(&s.scenery)
        .child(
            el().key(format!("scenery-{}", item.id))
                .pin(Some(0.0), Some(0.0), None, None)
                .size(room.w, h)
                .transition(
                    Transition::opacity()
                        .springs(rune::SpringPair::new(rune::Spring::new(0.8, 0.0), rune::Spring::new(0.8, 0.0))),
                )
                .pixels_fit(ready.pixels(), SurfaceFit::Fill),
        )
        .child(el().pin(Some(0.0), Some(0.0), None, None).size(room.w, h).linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [(0.0, t.bg.alpha(0.92)), (0.35, t.bg.alpha(0.62)), (0.75, t.bg.alpha(0.05)), (1.0, t.bg.alpha(0.0))],
        ))
        .child(el().pin(Some(0.0), Some(0.0), None, None).size(room.w, h).linear_gradient(
            std::f32::consts::PI,
            [(0.0, t.bg.alpha(0.3)), (0.25, t.bg.alpha(0.0)), (0.6, t.bg.alpha(0.55)), (1.0, t.bg)],
        ))
}

/// A quiet message in place of content.
pub(crate) fn empty(s: &Ui, title: &str, detail: &str) -> El {
    let t = &s.theme;
    col()
        .gap(8.0)
        .max_w(440.0)
        .child(text(title.to_owned()).font(font::HEADING).color(t.text).wrap())
        .child(text(detail.to_owned()).font(font::BODY).color(t.soft).wrap())
}
