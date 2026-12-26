use super::music::{Lead, song};
use super::scroller;
use crate::acts::acts;
use crate::art;
use crate::icons::*;
use crate::lang::{count, later, tr, trf};
use crate::parts::{CAPTION, GAP, Room, Tile, choices, cover_height, empty, round};
use crate::state::{Page, Shelf, Ui};
use crate::theme::font;
use jellyvision_core::{Card, Filter, Item, ItemKind, Part, Sort, View, api::UserData};
use rune::{Cursor, El, Tx, col, el, icon, row, text};

const SORTS: [(Sort, &str); 5] = [
    (Sort::Name, later("Name")),
    (Sort::Added, later("Recently added")),
    (Sort::Year, later("Year")),
    (Sort::Rating, later("Rating")),
    (Sort::Length, later("Length")),
];
const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, later("All")),
    (Filter::Unwatched, later("Unwatched")),
    (Filter::Started, later("Started")),
    (Filter::Watched, later("Watched")),
    (Filter::Favorites, later("Favourites")),
];

/// Nobody ticks off songs.
const HEARD: [(Filter, &str); 2] = [(Filter::All, later("All")), (Filter::Favorites, later("Favourites"))];
/// Books are read rather than watched.
const READ: [(Filter, &str); 5] = [
    (Filter::All, later("All")),
    (Filter::Unwatched, later("Unread")),
    (Filter::Started, later("Started")),
    (Filter::Watched, later("Read")),
    (Filter::Favorites, later("Favourites")),
];

/// What a library is a library of, as far as it makes a difference here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Titles,
    Music,
    Photos,
    Books,
}

impl Of {
    fn library(s: &Ui, id: &str) -> Self {
        let library = s.libraries.iter().find(|l| l.id == id);
        match library.and_then(|l| l.collection_type.as_deref()) {
            Some("music") => Self::Music,
            Some("homevideos" | "photos") => Self::Photos,
            Some("books") => Self::Books,
            _ => Self::Titles,
        }
    }

    fn parts(self) -> &'static [(Part, &'static str)] {
        match self {
            Self::Titles => &[],
            Self::Music => {
                const { &[(Part::Titles, later("Albums")), (Part::Artists, later("Artists")), (Part::Songs, later("Songs"))] }
            }
            Self::Photos => {
                const {
                    &[
                        (Part::Titles, later("Everything")),
                        (Part::Photos, later("Photos")),
                        (Part::Videos, later("Videos")),
                        (Part::Albums, later("Albums")),
                    ]
                }
            }
            Self::Books => {
                const {
                    &[
                        (Part::Titles, later("Everything")),
                        (Part::Books, later("Books")),
                        (Part::AudioBooks, later("Audiobooks")),
                    ]
                }
            }
        }
    }

    fn sorts(self) -> Vec<(Sort, &'static str)> {
        let fits = |s: &Sort| match self {
            Self::Photos => !matches!(s, Sort::Rating | Sort::Length),
            Self::Books => *s != Sort::Length,
            _ => true,
        };
        let name = |s, name| if self == Self::Photos && s == Sort::Year { later("Date taken") } else { name };
        SORTS.into_iter().filter(|(s, _)| fits(s)).map(|(s, n)| (s, name(s, n))).collect()
    }

    fn filters(self, part: Part) -> &'static [(Filter, &'static str)] {
        match self {
            Self::Titles => &FILTERS,
            Self::Books => &READ,
            Self::Photos if part == Part::Videos => &FILTERS,
            Self::Music | Self::Photos => &HEARD,
        }
    }

    /// All covers on a page are of one height, whatever is mixed there.
    fn cover(self, part: Part, first: ItemKind, w: f32) -> f32 {
        match self {
            Self::Photos => w,
            Self::Books if part != Part::AudioBooks => cover_height(ItemKind::Book, w),
            _ => cover_height(first, w),
        }
    }

    fn count(self, part: Part, n: usize) -> String {
        match (self, part) {
            (_, Part::Artists) => count("1 artist", "{n} artists", n),
            (_, Part::Songs) => count("1 song", "{n} songs", n),
            (_, Part::Photos) => count("1 photo", "{n} photos", n),
            (_, Part::Videos) => count("1 video", "{n} videos", n),
            (Self::Music, _) | (_, Part::Albums) => count("1 album", "{n} albums", n),
            (_, Part::Books) => count("1 book", "{n} books", n),
            (_, Part::AudioBooks) => count("1 audiobook", "{n} audiobooks", n),
            (Self::Photos, _) => count("1 photo or video", "{n} photos and videos", n),
            _ => count("1 title", "{n} titles", n),
        }
    }
}

/// Songs a queue takes from a list. Longer than anybody listens.
const MOST: usize = 5000;

impl Ui {
    /// Plays the songs on the open library page from number `at` on.
    fn play_cards(&mut self, at: usize, shuffle: bool, tx: &mut Tx) {
        let Some(shelf) = &self.shelf else { return };
        let songs = shelf.cards.iter().skip(at).take(MOST).map(item_of).collect();
        self.play_all(songs, 0, shuffle, tx);
    }
}

/// Where each letter begins, in the order they come. Whatever isn't one goes under `#`.
pub(crate) fn letters(view: &View, cards: &[Card]) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    if view.sort != Sort::Name {
        return out;
    }
    for (n, card) in cards.iter().enumerate() {
        let letter = sign(card.letter.unwrap_or('#'));
        if out.iter().all(|(known, _)| *known != letter) {
            out.push((letter, n));
        }
    }
    out
}

/// The letter as it stands on the bar.
fn sign(c: char) -> char {
    if c.is_alphabetic() { c.to_uppercase().next().unwrap_or(c) } else { '#' }
}

impl Ui {
    /// Shows the first title that starts with a letter, and goes there if asked to.
    pub(crate) fn go_to_letter(&mut self, letter: char, go: bool, tx: &mut Tx) -> bool {
        let Some(shelf) = &self.shelf else { return false };
        let Some(&(_, first)) = shelf.letters.iter().find(|(l, _)| *l == sign(letter)) else { return false };
        let Some(id) = shelf.cards.get(first).map(|c| c.id.clone()) else { return false };
        let (key, songs) = (self.page().key(), shelf.view.part == Part::Songs);
        let (count, kind, part) = (shelf.cards.len(), shelf.cards[0].kind, shelf.view.part);
        let of = Of::library(self, &shelf.id);
        let focus = go && tx.focus_visible();
        tx.read_scroll_offset(key.clone(), move |s: &mut Ui, at, tx| {
            let Some(at) = at else { return };
            let room = s.room.get();
            let (cols, high) = if songs {
                (1, 60.0)
            } else {
                let (cols, w, _) = room.posters();
                (cols, of.cover(part, kind, w) + CAPTION + GAP)
            };
            // Everything below the list's top is known, so that is found from the page's end.
            let gap = if songs { 0.0 } else { GAP };
            let list = count.div_ceil(cols) as f32 * high - gap;
            let top = at.max[1] + room.h - room.foot() - list;
            let y = top + (first / cols) as f32 * high - 24.0;
            tx.scroll_to_instant(key, 0.0, y.clamp(0.0, at.max[1]));
            if focus {
                tx.focus_when_shown(if songs { format!("song-{first}") } else { id }, true);
            }
        });
        true
    }
}

/// Along the right edge: a press on a letter leads to where it begins.
fn letter_bar(s: &Ui, room: Room, shelf: &Shelf) -> Option<El> {
    let t = &s.theme;
    if shelf.cards.len() < 40 || shelf.letters.len() < 3 {
        return None;
    }
    let (above, below) = (12.0, if room.narrow() { 84.0 } else { 12.0 } + room.bar);
    let wide = if room.narrow() { room.gutter } else { 27.0 };
    let high = ((room.h - above - below) / shelf.letters.len() as f32).min(24.0);
    let style = rune::TextStyle::new((high * 0.62).min(12.0), 600.0);
    Some(
        col()
            .key("letters")
            .role("navigation")
            .label(tr("Go to a letter"))
            .pin(None, Some(above), Some(0.0), None)
            .w(wide)
            .h(room.h - above - below)
            .justify_center()
            .children(shelf.letters.iter().map(|&(letter, _)| {
                row()
                    .key(format!("letter-{letter}"))
                    .role("button")
                    .label(letter.to_string())
                    .size(wide, high)
                    .center()
                    .radius(7.0)
                    .hover(t.text.alpha(0.12))
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| {
                        s.go_to_letter(letter, false, tx);
                    })
                    .child(text(letter.to_string()).font(style).color(t.soft))
            })),
    )
}

/// As much of a title as its card says.
pub(crate) fn item_of(c: &Card) -> Item {
    let music = c.music.as_deref().cloned().unwrap_or_default();
    let percentage = (c.progress > 0.0).then(|| f64::from(c.progress) * 100.0);
    Item {
        id: c.id.clone(),
        name: c.name.clone(),
        kind: c.kind,
        artists: vec![music.artist],
        album: music.album,
        album_id: music.album_id,
        album_primary_image_tag: music.album_cover,
        run_time_ticks: music.ticks,
        image_tags: c.poster.iter().map(|p| ("Primary".to_owned(), p.clone())).collect(),
        user_data: UserData {
            is_favorite: c.favorite,
            played: c.played,
            played_percentage: percentage,
            ..UserData::default()
        },
        ..Item::default()
    }
}

fn songs(s: &Ui, room: Room, shelf: &Shelf) -> El {
    let w = room.content();
    col()
        .key("songs")
        .w_full()
        .pl(room.left())
        .pr(room.gutter)
        .virtual_grid(
            shelf.cards.len(),
            (w, 60.0),
            |s: &Ui, i| s.shelf.as_ref().and_then(|x| Some(x.cards.get(i)?.id.as_str())).unwrap_or_default().into(),
            move |s: &Ui, i| {
                let Some(c) = s.shelf.as_ref().and_then(|x| x.cards.get(i)) else { return el() };
                let music = c.music.as_deref().cloned().unwrap_or_default();
                let px = 44.0 * s.density.get();
                let own = art::poster(&c.id, c.poster.as_deref(), px);
                let cover = own.or_else(|| art::poster(music.album_id.as_deref()?, music.album_cover.as_deref(), px));
                let under = [Some(music.artist), music.album].into_iter().flatten().filter(|x| !x.is_empty());
                let under = under.collect::<Vec<_>>().join("  ·  ");
                let seconds = music.ticks.map(jellyvision_core::api::ticks_to_seconds);
                let line = song(s, format!("song-{i}"), Lead::Cover(cover), &c.name, &under, seconds, &c.id)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.play_cards(i, false, tx));
                row().w(w).h(60.0).items_center().child(acts(line, &item_of(c)))
            },
        )
        .virtual_grid_cols(1)
        .virtual_rows_version((shelf.version, s.watching.as_ref().map(|w| w.id.clone())))
        .virtual_overscan(0.75, 1.0)
}

/// All there is to narrow the library down by. Pressing what is on turns it off.
fn narrow(s: &Ui, shelf: &Shelf) -> El {
    let (t, f, v) = (&s.theme, &shelf.facets, &shelf.view);
    let decades: Vec<_> = f.decades.iter().map(|d| (*d, format!("{d}s"))).collect();
    let line = |label: &str, chips: Vec<El>| {
        (!chips.is_empty()).then(|| {
            col()
                .gap(8.0)
                .role("group")
                .label(label.to_owned())
                .child(text(label.to_owned()).font(font::META).color(t.faint))
                .child(row().gap(6.0).flex_wrap().children(chips))
        })
    };
    let chip = |key: String, name: &str, on: bool| {
        row()
            .key(key)
            .role("checkbox")
            .checked(on)
            .label(name.to_owned())
            .h(34.0)
            .px(13.0)
            .center()
            .radius(17.0)
            .fill(if on { t.text } else { t.text.alpha(0.08) })
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .child(text(name.to_owned()).font(font::META).color(if on { t.bg } else { t.text }))
    };
    // An answer in place of the one that is on, or none when it is that one.
    fn flip<T: PartialEq>(held: &mut Option<T>, to: T) {
        *held = if held.as_ref() == Some(&to) { None } else { Some(to) };
    }
    let genres = f.genres.iter().map(|g| {
        let to = g.clone();
        chip(format!("genre-{g}"), g, v.genre.as_ref() == Some(g))
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.arrange(|v| flip(&mut v.genre, to.clone()), tx))
    });
    let decades = decades.iter().map(|(d, name)| {
        let d = *d;
        chip(format!("decade-{d}"), name, v.decade == Some(d))
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.arrange(|v| flip(&mut v.decade, d), tx))
    });
    let ages = f.age_ratings.iter().map(|a| {
        let to = a.clone();
        chip(format!("age-{a}"), a, v.age_rating.as_ref() == Some(a))
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.arrange(|v| flip(&mut v.age_rating, to.clone()), tx))
    });
    let studios = f.studios.iter().map(|x| {
        let to = x.clone();
        chip(format!("studio-{x}"), x, v.studio.as_ref() == Some(x))
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.arrange(|v| flip(&mut v.studio, to.clone()), tx))
    });
    col()
        .key("narrow")
        .gap(16.0)
        .children(line(tr("Genre"), genres.collect()))
        .children(line(tr("Decade"), decades.collect()))
        .children(line(tr("Age rating"), ages.collect()))
        .children(line(tr("Studio"), studios.collect()))
}

pub(super) fn view(s: &Ui, room: Room, id: &str) -> El {
    let page = shown(s, room, id);
    let bar = s.shelf.as_ref().filter(|x| x.id == id).and_then(|shelf| letter_bar(s, room, shelf));
    el().key("library").pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h).child(page).children(bar)
}

fn shown(s: &Ui, room: Room, id: &str) -> El {
    let t = &s.theme;
    let name = s.libraries.iter().find(|l| l.id == id).map_or("", |l| l.name.as_str());
    let page = scroller(s, room, Page::Library(id.to_owned()).key());
    let Some(shelf) = s.shelf.as_ref().filter(|x| x.id == id) else { return page };

    let of = Of::library(s, id);
    let part = shelf.view.part;
    let count = match (shelf.cards.len(), shelf.syncing) {
        (n, true) => trf!("{n} so far, still loading", n = n),
        (n, _) => of.count(part, n),
    };
    let heading = row()
        .items_baseline()
        .gap(14.0)
        .child(text(name.to_owned()).font(font::PAGE).color(t.text))
        .child(text(count).font(font::META).color(t.faint));
    let view = &shelf.view;
    let filter = view.filter;
    let narrowed = [view.genre.is_some(), view.decade.is_some(), view.age_rating.is_some(), view.studio.is_some()];
    let narrowed = narrowed.into_iter().filter(|on| *on).count();
    let more = match narrowed {
        0 => tr("Filters").to_owned(),
        n => trf!("Filters ({n})", n = n),
    };
    let lit = s.filtering || narrowed > 0;
    let controls = row()
        .gap(28.0)
        .flex_wrap()
        .child(
            row()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .max_w(room.content())
                .child(
                    choices(s, "sort", tr("Sort by"), &of.sorts(), view.sort, |s, sort, tx| {
                        s.arrange(|v| (v.sort, v.reversed) = (sort, false), tx)
                    })
                    .max_w(room.content()),
                )
                .child(
                    round(
                        s,
                        "reverse",
                        if view.reversed { &UP } else { &DOWN },
                        tr("The other way round"),
                        view.reversed,
                    )
                    .size(38.0, 38.0)
                    .on_press(|s: &mut Ui, tx: &mut Tx| s.arrange(|v| v.reversed = !v.reversed, tx)),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .max_w(room.content())
                .child(
                    choices(s, "filter", tr("Show"), of.filters(part), filter, |s, filter, tx| {
                        s.arrange(|v| v.filter = filter, tx)
                    })
                    .max_w(room.content()),
                )
                .child(
                    row()
                        .key("filters")
                        .role("button")
                        .label(more.clone())
                        .expanded(s.filtering)
                        .h(38.0)
                        .px(15.0)
                        .gap(7.0)
                        .center()
                        .radius(19.0)
                        .border(1.0, t.text.alpha(if lit { 0.6 } else { 0.25 }))
                        .hover(t.text.alpha(0.08))
                        .focusable(true)
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut Ui| s.filtering = !s.filtering)
                        .child(icon(&SETTINGS, 16.0).color(t.text))
                        .child(text(more).font(font::META).color(t.text)),
                )
                .children((narrowed > 0).then(|| {
                    round(s, "filters-clear", &CLOSE, tr("Clear the filters"), false).size(38.0, 38.0).on_press(
                        |s: &mut Ui, tx: &mut Tx| {
                            s.arrange(|v| (v.genre, v.decade, v.age_rating, v.studio) = (None, None, None, None), tx)
                        },
                    )
                })),
        );
    let parts = (!of.parts().is_empty()).then(|| {
        row()
            .gap(10.0)
            .items_center()
            .child(
                choices(s, "part", tr("Look through"), of.parts(), part, |s, part, tx| {
                    // Artists have neither a year nor a genre to go by.
                    s.arrange(|v| *v = View { part, ..View::default() }, tx)
                })
                .max_w(room.content()),
            )
            .children((part == Part::Songs && !shelf.cards.is_empty()).then(|| {
                round(s, "shuffle", &SHUFFLE, tr("Shuffle these songs"), false)
                    .size(38.0, 38.0)
                    .on_press(|s: &mut Ui, tx: &mut Tx| s.play_cards(0, true, tx))
            }))
    });
    let controls = col().gap(18.0).children(parts).child(controls).children(s.filtering.then(|| narrow(s, shelf)));
    let page =
        page.child(col().pl(room.left()).pr(room.gutter).pt(34.0).pb(24.0).gap(18.0).child(heading).child(controls));

    if shelf.cards.is_empty() {
        let message = match (shelf.syncing, filter) {
            (false, _) if narrowed > 0 => {
                empty(s, tr("Nothing matches these filters"), tr("Take one of them away to see more of this library."))
            }
            (true, _) => empty(
                s,
                tr("Loading this library"),
                tr("Titles appear here as they arrive. Next time they'll be here at once."),
            ),
            (_, Filter::All) => empty(
                s,
                tr("This library is empty"),
                tr("Add something to it on your server and it will show up here."),
            ),
            (_, Filter::Unwatched) if of == Of::Books => {
                empty(s, tr("Nothing left to read"), tr("You've read everything in this library."))
            }
            (_, Filter::Watched) if of == Of::Books => {
                empty(s, tr("Nothing read yet"), tr("What you've read to the end shows up here."))
            }
            (_, Filter::Unwatched) => {
                empty(s, tr("Nothing left to watch"), tr("You've seen everything in this library."))
            }
            (_, Filter::Watched) => {
                empty(s, tr("Nothing watched yet"), tr("What you've seen to the end shows up here."))
            }
            (_, Filter::Started) => {
                empty(s, tr("Nothing begun"), tr("Titles you've stopped in the middle of show up here."))
            }
            (_, Filter::Favorites) => {
                empty(s, tr("No favourites yet"), tr("Mark a title with the heart on its page to find it here."))
            }
        };
        return page.child(row().pl(room.left()).pt(40.0).child(message));
    }

    if part == Part::Songs {
        return page.child(songs(s, room, shelf)).child(el().h(room.foot()));
    }
    let (cols, w, _) = room.posters();
    let h = of.cover(part, shelf.cards[0].kind, w);
    page.child(
        col()
            .key("grid")
            .w_full()
            .pl(room.left())
            .pr(room.gutter)
            .gap(GAP)
            .virtual_grid(
                shelf.cards.len(),
                (w, h + CAPTION),
                |s: &Ui, i| s.shelf.as_ref().and_then(|x| Some(x.cards.get(i)?.id.as_str())).unwrap_or_default().into(),
                move |s: &Ui, i| {
                    let Some(card) = s.shelf.as_ref().and_then(|x| x.cards.get(i)) else { return el() };
                    let open = item_of(card);
                    acts(Tile::card(s, card, w).build(s, w, h), &item_of(card))
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.enter(&open, tx))
                },
            )
            .virtual_grid_cols(cols)
            .virtual_rows_version((shelf.version, cols, h as u32))
            .virtual_overscan(0.75, 1.0),
    )
    .child(el().h(room.foot()))
}
