use super::music::{Lead, song};
use super::scroller;
use crate::acts::acts;
use crate::art;
use crate::icons::*;
use crate::parts::{CAPTION, GAP, Room, Tile, choices, cover_height, empty, round};
use crate::state::{Page, Shelf, Ui};
use crate::theme::font;
use jellyvision_core::{Card, Filter, Item, Part, Sort, View, api::UserData};
use rune::{Cursor, El, Tx, col, el, icon, row, text};

const SORTS: [(Sort, &str); 5] = [
    (Sort::Name, "Name"),
    (Sort::Added, "Recently added"),
    (Sort::Year, "Year"),
    (Sort::Rating, "Rating"),
    (Sort::Length, "Length"),
];
const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, "All"),
    (Filter::Unwatched, "Unwatched"),
    (Filter::Started, "Started"),
    (Filter::Watched, "Watched"),
    (Filter::Favorites, "Favourites"),
];

/// Nobody ticks off songs.
const HEARD: [(Filter, &str); 2] = [(Filter::All, "All"), (Filter::Favorites, "Favourites")];
const PARTS: [(Part, &str); 3] = [(Part::Titles, "Albums"), (Part::Artists, "Artists"), (Part::Songs, "Songs")];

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

/// As much of a title as its card says.
fn item_of(c: &Card) -> Item {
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
    col()
        .key("narrow")
        .gap(16.0)
        .children(line("Genre", genres.collect()))
        .children(line("Decade", decades.collect()))
        .children(line("Age rating", ages.collect()))
}

pub(super) fn view(s: &Ui, room: Room, id: &str) -> El {
    let t = &s.theme;
    let name = s.libraries.iter().find(|l| l.id == id).map_or("", |l| l.name.as_str());
    let page = scroller(s, room, Page::Library(id.to_owned()).key());
    let Some(shelf) = s.shelf.as_ref().filter(|x| x.id == id) else { return page };

    let music = s.libraries.iter().any(|l| l.id == id && l.collection_type.as_deref() == Some("music"));
    let part = shelf.view.part;
    let what = match (music, part) {
        (_, Part::Artists) => "artist",
        (_, Part::Songs) => "song",
        (true, _) => "album",
        _ => "title",
    };
    let count = match (shelf.cards.len(), shelf.syncing) {
        (n, true) => format!("{n} so far, still loading"),
        (1, _) => format!("1 {what}"),
        (n, _) => format!("{n} {what}s"),
    };
    let heading = row()
        .items_baseline()
        .gap(14.0)
        .child(text(name.to_owned()).font(font::PAGE).color(t.text))
        .child(text(count).font(font::META).color(t.faint));
    let view = &shelf.view;
    let filter = view.filter;
    let narrowed = [view.genre.is_some(), view.decade.is_some(), view.age_rating.is_some()];
    let narrowed = narrowed.into_iter().filter(|on| *on).count();
    let more = match narrowed {
        0 => "Filters".to_owned(),
        n => format!("Filters ({n})"),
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
                .child(choices(s, "sort", "Sort by", &SORTS, view.sort, |s, sort, tx| {
                    s.arrange(|v| (v.sort, v.reversed) = (sort, false), tx)
                }))
                .child(
                    round(s, "reverse", if view.reversed { &UP } else { &DOWN }, "The other way round", view.reversed)
                        .size(38.0, 38.0)
                        .on_press(|s: &mut Ui, tx: &mut Tx| s.arrange(|v| v.reversed = !v.reversed, tx)),
                ),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .child(choices(s, "filter", "Show", if music { &HEARD } else { &FILTERS }, filter, |s, filter, tx| {
                    s.arrange(|v| v.filter = filter, tx)
                }))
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
                    round(s, "filters-clear", &CLOSE, "Clear the filters", false).size(38.0, 38.0).on_press(
                        |s: &mut Ui, tx: &mut Tx| {
                            s.arrange(|v| (v.genre, v.decade, v.age_rating) = (None, None, None), tx)
                        },
                    )
                })),
        );
    let parts = music.then(|| {
        row()
            .gap(10.0)
            .items_center()
            .child(choices(s, "part", "Look through", &PARTS, part, |s, part, tx| {
                // Artists have neither a year nor a genre to go by.
                s.arrange(|v| *v = View { part, ..View::default() }, tx)
            }))
            .children((part == Part::Songs && !shelf.cards.is_empty()).then(|| {
                round(s, "shuffle", &SHUFFLE, "Shuffle these songs", false)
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
                empty(s, "Nothing matches these filters", "Take one of them away to see more of this library.")
            }
            (true, _) => empty(
                s,
                "Loading this library",
                "Titles appear here as they arrive. Next time they'll be here at once.",
            ),
            (_, Filter::All) => {
                empty(s, "This library is empty", "Add something to it on your server and it will show up here.")
            }
            (_, Filter::Unwatched) => empty(s, "Nothing left to watch", "You've seen everything in this library."),
            (_, Filter::Watched) => empty(s, "Nothing watched yet", "What you've seen to the end shows up here."),
            (_, Filter::Started) => empty(s, "Nothing begun", "Titles you've stopped in the middle of show up here."),
            (_, Filter::Favorites) => {
                empty(s, "No favourites yet", "Mark a title with the heart on its page to find it here.")
            }
        };
        return page.child(row().pl(room.left()).pt(40.0).child(message));
    }

    if part == Part::Songs {
        return page.child(songs(s, room, shelf)).child(el().h(room.foot()));
    }
    let (cols, w, _) = room.posters();
    let h = cover_height(shelf.cards[0].kind, w);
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
                    let id = card.id.clone();
                    acts(Tile::card(s, card, w).build(s, w, h), &item_of(card))
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
                },
            )
            .virtual_grid_cols(cols)
            .virtual_rows_version((shelf.version, cols, h as u32))
            .virtual_overscan(0.75, 1.0),
    )
    .child(el().h(room.foot()))
}
