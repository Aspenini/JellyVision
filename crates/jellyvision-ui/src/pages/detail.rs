use super::music::{Lead, song};
use super::{back_button, scroller};
use crate::acts::acts;
use crate::art;
use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{
    CAPTION, GAP, Room, Tile, arrows, button, choices, cover_height, empty, facts, picture, round, scenery, shelf,
};
use crate::state::{Page, Ui, next_episode};
use crate::theme::font;
use jellyvision_core::{Command, Detail, Gather, Item, ItemKind, Network, PlaylistEdit};
use rune::{Cursor, El, Tx, col, el, row, text};

pub(super) fn view(s: &Ui, room: Room, id: &str) -> El {
    let page = el().key(format!("detail-{id}")).pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h);
    let back = || row().pin(Some(room.left()), Some(24.0), None, None).children(back_button(s));
    let Some(d) = s.detail.as_ref().filter(|d| d.item.id == id) else {
        let page = page.child(back());
        return if s.detail_failed.as_deref() == Some(id) {
            let message = empty(
                s,
                tr("This page isn't available"),
                tr("It hasn't been stored on this computer, and the server can't be reached."),
            );
            page.child(row().pl(room.left()).pt(room.h * 0.35).child(message))
        } else {
            page
        };
    };
    let item = &d.item;
    let mut body = scroller(s, room, Page::Detail(id.to_owned()).key()).child(
        col()
            .w_full()
            .min_h((room.h * 0.66).max(380.0))
            .pt(92.0)
            .pl(room.left())
            .pr(room.gutter)
            .pb(30.0)
            .justify_end()
            .child(match item.kind {
                // Covers are how people know their records.
                // And their books.
                ItemKind::MusicAlbum | ItemKind::MusicArtist | ItemKind::Book | ItemKind::AudioBook
                    if room.w >= 1000.0 =>
                {
                    let cover = art::poster_of(item, 240.0 * s.density.get());
                    let cover = picture(s, cover.as_ref(), 240.0, cover_height(item.kind, 240.0), item.kind);
                    row().gap(34.0).items_end().child(cover).child(summary(s, room, d))
                }
                _ => summary(s, room, d),
            }),
    );

    if !d.seasons.is_empty() {
        body = body.child(seasons(s, room, d));
    }
    if gathers(item.kind) {
        body = body.child(titles(s, room, d));
    }
    let cast: Vec<_> = item.people.iter().filter(|p| p.kind.as_deref() != Some("Writer")).take(20).collect();
    if !cast.is_empty() {
        body = body.child(shelf(
            s,
            room,
            "people",
            Some((tr("Cast and crew"), None)),
            cast.len(),
            (118.0, 118.0 + CAPTION),
            |_, i| format!("person:{i}").into(),
            |s, i| {
                let people = s.detail.iter().flat_map(|d| &d.item.people);
                let Some(p) = people.filter(|p| p.kind.as_deref() != Some("Writer")).nth(i) else { return el() };
                let t = &s.theme;
                let photo = art::poster(&p.id, p.primary_image_tag.as_deref(), 118.0 * s.density.get());
                let role = p
                    .role
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| format::part_of(p.kind.as_deref().unwrap_or_default()));
                col()
                    .w(118.0)
                    .gap(9.0)
                    .items_center()
                    .child(picture(s, photo.as_ref(), 104.0, 104.0, ItemKind::Person).clip_rounded(52.0))
                    .child(
                        col()
                            .items_center()
                            .gap(2.0)
                            .child(text(p.name.clone()).font(font::CARD).color(t.text).max_w(118.0).truncate())
                            .child(text(role.to_owned()).font(font::META).color(t.faint).max_w(118.0).truncate()),
                    )
            },
        ));
    }
    if !d.extras.is_empty() {
        let w = room.wide().min(260.0);
        let h = w * 9.0 / 16.0;
        let of = |s: &Ui, i: usize| s.detail.as_ref().and_then(|d| d.extras.get(i)).cloned();
        body = body.child(
            shelf(
                s,
                room,
                "extras",
                Some((tr("Trailers and extras"), None)),
                d.extras.len(),
                (w, h + CAPTION),
                move |s, i| format!("extra:{}", of(s, i).map(|x| x.id).unwrap_or_default()).into(),
                move |s, i| {
                    let Some(x) = of(s, i) else { return el() };
                    acts(Tile::extra(s, &x, w).build(s, w, h), &x)
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.play(&x, false, tx))
                },
            )
            .mt(18.0),
        );
    }
    if !d.similar.is_empty() {
        let w = room.poster();
        let h = cover_height(d.similar[0].kind, w);
        let of = |s: &Ui, i: usize| s.detail.as_ref().and_then(|d| d.similar.get(i)).cloned();
        body = body.child(
            shelf(
                s,
                room,
                "similar",
                Some((tr("More like this"), None)),
                d.similar.len(),
                (w, h + CAPTION),
                move |s, i| format!("similar:{}", of(s, i).map(|x| x.id).unwrap_or_default()).into(),
                move |s, i| {
                    let Some(x) = of(s, i) else { return el() };
                    acts(Tile::poster(s, &x, w).build(s, w, h), &x)
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.enter(&x, tx))
                },
            )
            .mt(18.0),
        );
    }
    page.child(scenery(s, room, Some(item))).child(body.child(el().h(room.foot()))).child(back())
}

fn summary(s: &Ui, room: Room, d: &Detail) -> El {
    let (t, item) = (&s.theme, &d.item);
    let share = if room.narrow() { 1.0 } else { 0.62 };
    let w = (room.content() * share).min(760.0);
    let mut out = col().w(w).gap(14.0);
    if let (ItemKind::Episode | ItemKind::Season, Some(series), Some(id)) =
        (item.kind, &item.series_name, item.series_id.clone())
    {
        out = out.child(
            row()
                .key("series")
                .role("link")
                .label(trf!("Go to {series}", series = series))
                .self_start()
                .focusable(true)
                .radius(6.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
                .child(text(series.clone()).font(font::HEADING).color(t.accent)),
        );
    }
    let artist = item.album_artists.first().filter(|a| item.kind == ItemKind::MusicAlbum && !a.id.is_empty());
    if let Some(artist) = artist {
        let id = artist.id.clone();
        out = out.child(
            row()
                .key("artist")
                .role("link")
                .label(trf!("Go to {name}", name = artist.name))
                .self_start()
                .focusable(true)
                .radius(6.0)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
                .child(text(artist.name.clone()).font(font::HEADING).color(t.accent)),
        );
    }
    out = out.child(
        text(item.name.clone())
            .font(if room.w < 1000.0 { font::HERO_SMALL } else { font::HERO })
            .color(t.text)
            .max_w(w)
            .wrap()
            .max_lines(3),
    );
    let mut known = format::facts(item);
    if item.kind == ItemKind::Episode {
        // The name is already the title.
        known.splice(..1, format::episode_number(item));
    }
    known.extend((!item.genres.is_empty()).then(|| item.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ")));
    out = out.child(facts(t, known));
    if let Some(line) = item.taglines.first() {
        out = out.child(text(line.clone()).font(font::HEADING).color(t.text).max_w(w).wrap());
    }
    if let Some(overview) = item.overview.as_deref().filter(|o| !o.is_empty()) {
        out =
            out.child(text(overview.to_owned()).font(font::BODY).color(t.soft).max_w(w.min(640.0)).wrap().max_lines(7));
    }

    let several = playable(d);
    // A series plays its next episode.
    let target = if item.kind.is_playable() { Some(item) } else { next_episode(&d.episodes) };
    let mut buttons = row().gap(10.0).mt(6.0).flex_wrap();
    if let Some(target) = target {
        let number = (target.id != item.id).then(|| format::episode_number(target)).flatten();
        let label = match (number, format::left(target)) {
            (Some(n), Some(left)) => trf!("Resume {n}  ·  {left}", n = n, left = left),
            (Some(n), None) => trf!("Play {n}", n = n),
            (None, Some(left)) => trf!("Resume  ·  {left}", left = left),
            (None, None) => tr("Play").into(),
        };
        let play = target.clone();
        buttons = buttons.child(
            button(s, "play", Some(&PLAY), label, true)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.play(&play, false, tx)),
        );
        if target.progress() > 0.0 {
            let again = target.clone();
            buttons = buttons.child(
                button(s, "restart", Some(&RESTART), tr("Start over"), false)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.play(&again, true, tx)),
            );
        }
    }
    if item.kind == ItemKind::Book {
        buttons = buttons.child(reading(s, item));
    }
    if d.titles.iter().flatten().any(|i| i.kind == ItemKind::Photo) && item.kind == ItemKind::PhotoAlbum {
        buttons = buttons.child(button(s, "play", Some(&PLAY), tr("Slideshow"), true).on_press(Ui::show_slides));
    }
    if several.len() > 1 {
        if target.is_none() {
            buttons = buttons.child(
                button(s, "play", Some(&PLAY), tr("Play all"), true)
                    .on_press(|s: &mut Ui, tx: &mut Tx| s.play_page(None, false, tx)),
            );
        }
        buttons = buttons.child(
            round(s, "shuffle", &SHUFFLE, tr("Shuffle"), false)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.play_page(None, true, tx)),
        );
    }
    if item.kind == ItemKind::MusicArtist {
        let (all, any) = (Gather::By(item.id.clone()), Gather::By(item.id.clone()));
        buttons = buttons
            .child(
                button(s, "play", Some(&PLAY), tr("Play all"), true)
                    .on_press(move |s: &mut Ui| s.gather(all.clone(), false)),
            )
            .child(
                round(s, "shuffle", &SHUFFLE, tr("Shuffle"), false)
                    .on_press(move |s: &mut Ui| s.gather(any.clone(), true)),
            );
    }
    if item.kind.is_music() {
        let mix = Gather::Mix(item.id.clone());
        buttons = buttons.child(
            button(s, "mix", Some(&MIX), tr("Mix"), false).on_press(move |s: &mut Ui| s.gather(mix.clone(), false)),
        );
    }
    if let Some(trailer) = trailer(d) {
        buttons = buttons.child(
            button(s, "trailer", Some(&TRAILER), tr("Trailer"), false)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.play_trailer(&trailer, tx)),
        );
    }
    let (watched, loved, wanted): (Item, Item, Item) = (item.clone(), item.clone(), item.clone());
    let there = target.cloned().unwrap_or_else(|| item.clone());
    let (played, favorite) = (item.user_data.played, item.user_data.is_favorite);
    out = out.child(
        buttons
            .children((!matches!(item.kind, ItemKind::Person | ItemKind::PhotoAlbum) && !item.kind.is_music()).then(
                || {
                    round(s, "watched", &CHECK, format::mark(item), played)
                        .on_press(move |s: &mut Ui| s.toggle_played(&watched))
                },
            ))
            .children((!matches!(item.kind, ItemKind::Person | ItemKind::Playlist)).then(|| {
                round(s, "add-to-playlist", &PLAYLIST, tr("Add to a playlist"), false)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.add_to_playlist(&wanted, tx))
            }))
            .children((!matches!(item.kind, ItemKind::Person | ItemKind::PhotoAlbum | ItemKind::Book)).then(|| {
                round(s, "cast", &CAST, tr("Play on another device"), false)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.cast(Some(there.clone()), tx))
            }))
            .child(
                round(
                    s,
                    "favorite",
                    if favorite { &HEART_FULL } else { &HEART },
                    if favorite { tr("Remove from favourites") } else { tr("Add to favourites") },
                    favorite,
                )
                .on_press(move |s: &mut Ui| s.toggle_favorite(&loved)),
            ),
    );
    if let Some((_, why)) = s.unread.as_ref().filter(|u| u.0 == item.id) {
        out = out.child(text(why.clone()).font(font::BODY).color(t.text).max_w(w.min(640.0)).wrap());
    }
    let chosen = s.versions.get(&item.id);
    let source = item.media_sources.iter().position(|x| Some(&x.id) == chosen).unwrap_or(0);
    if item.media_sources.len() > 1 {
        let names: Vec<_> = item.media_sources.iter().map(format::version).collect();
        let names: Vec<_> = names.iter().enumerate().map(|(n, name)| (n, name.as_str())).collect();
        out = out.child(choices(s, "version", tr("Version"), &names, source, |s, n, _| {
            let Some(d) = &s.detail else { return };
            if let Some(source) = d.item.media_sources.get(n) {
                s.versions.insert(d.item.id.clone(), source.id.clone());
            }
        }));
    }
    let technical = item.media_sources.get(source).map(format::technical).unwrap_or_default();
    if !technical.is_empty() {
        out = out.child(row().gap(8.0).mt(4.0).flex_wrap().children(technical.into_iter().map(|f| {
            row()
                .h(26.0)
                .px(9.0)
                .center()
                .radius(6.0)
                .border(1.0, t.text.alpha(0.28))
                .child(text(f).font(font::META).color(t.soft))
        })));
    }
    out
}

/// Opens a book, or says how much of it has come.
fn reading(s: &Ui, item: &Item) -> El {
    if let Some((_, part)) = s.opening.as_ref().filter(|o| o.0.id == item.id) {
        let label = match (part * 100.0).round() {
            0.0 => tr("Opening").to_owned(),
            n => trf!("Opening, {n} %", n = n),
        };
        return button(s, "play", Some(&BOOK), label, true).opacity(0.7);
    }
    let begun = item.user_data.playback_position_ticks > 0;
    let label = match (item.progress() * 100.0).round() {
        _ if !begun => tr("Read").to_owned(),
        // Another device was the last to read it, and only said where it stopped.
        0.0 => tr("Continue reading").to_owned(),
        n => trf!("Continue  ·  {n} %", n = n),
    };
    let item = item.clone();
    button(s, "play", Some(&BOOK), label, true).on_press(move |s: &mut Ui| s.read(&item))
}

#[derive(Clone, Debug, PartialEq)]
enum Trailer {
    Here(Box<Item>),
    /// Opens in the browser.
    Elsewhere(String),
}

/// The server's own copy goes before a link: it plays here, and is still there in ten years.
fn trailer(d: &Detail) -> Option<Trailer> {
    if let Some(own) = d.extras.iter().find(|x| format::extra(x) == "Trailer") {
        return Some(Trailer::Here(Box::new(own.clone())));
    }
    // Whatever else a server may have written down there is not for the system to open.
    let web = |url: &&String| url.starts_with("https://") || url.starts_with("http://");
    d.item.remote_trailers.iter().filter_map(|l| l.url.as_ref()).find(web).cloned().map(Trailer::Elsewhere)
}

impl Ui {
    fn play_trailer(&mut self, trailer: &Trailer, tx: &mut Tx) {
        match trailer {
            Trailer::Here(item) => self.play(item, true, tx),
            Trailer::Elsewhere(url) => {
                if tx.open_url(url).is_err() {
                    self.say(tr("The trailer's address doesn't work.").into());
                }
            }
        }
    }
}

/// What on a page can be played one after another.
fn playable(d: &Detail) -> Vec<Item> {
    let all = match d.item.kind {
        ItemKind::Series => &d.episodes,
        ItemKind::BoxSet | ItemKind::Playlist | ItemKind::MusicAlbum => d.titles.as_deref().unwrap_or_default(),
        _ => return Vec::new(),
    };
    all.iter().filter(|i| i.kind.is_playable()).cloned().collect()
}

impl Ui {
    /// Plays everything on the open page, from the item `id` on or from the first.
    pub(crate) fn play_page(&mut self, id: Option<&str>, shuffle: bool, tx: &mut Tx) {
        let Some(d) = &self.detail else { return };
        let all = playable(d);
        let at = id.and_then(|id| all.iter().position(|i| i.id == id)).unwrap_or(0);
        self.play_all(all, at, shuffle, tx);
    }
}

fn of(s: &Ui, i: usize) -> Option<&Item> {
    s.detail.as_ref()?.titles.as_ref()?.get(i)
}

/// Whether an item's page is about what is in it.
pub(crate) fn gathers(kind: ItemKind) -> bool {
    use ItemKind::*;
    matches!(kind, BoxSet | Person | Playlist | MusicAlbum | MusicArtist | PhotoAlbum)
}

/// Everything in a collection, or by a person.
fn titles(s: &Ui, room: Room, d: &Detail) -> El {
    let person = d.item.kind == ItemKind::Person;
    let out = col().w_full().mb(26.0);
    let Some(titles) = &d.titles else {
        // Still on their way, unless there is nobody to send them.
        let message = tr("They haven't been stored on this computer, and the server can't be reached.");
        let message = (s.network == Network::Offline).then(|| empty(s, tr("The titles can't be shown"), message));
        return out.children(message.map(|m| row().pl(room.left()).child(m)));
    };
    if titles.is_empty() {
        let message = if person {
            empty(s, tr("Nothing here yet"), tr("None of the films or series on your server list this person."))
        } else if d.item.kind.is_music() {
            empty(s, tr("Nothing here yet"), tr("The server lists no music for this."))
        } else if d.item.kind == ItemKind::PhotoAlbum {
            empty(s, tr("This album is empty"), tr("Add photos to its folder on your server and they'll show up here."))
        } else if d.item.kind == ItemKind::Playlist {
            empty(
                s,
                tr("This playlist is empty"),
                tr("Add something to it from the page of a film, a series or an episode."),
            )
        } else {
            empty(s, tr("This collection is empty"), tr("Add something to it on your server and it will show up here."))
        };
        return out.child(row().pl(room.left()).child(message));
    }
    if matches!(d.item.kind, ItemKind::Playlist | ItemKind::MusicAlbum) {
        return out.child(tracks(room, titles.len(), if titles[0].kind == ItemKind::Audio { 60.0 } else { 76.0 }));
    }
    let (cols, w, _) = room.posters();
    // Photos and the odd video among them, side by side.
    let h = if d.item.kind == ItemKind::PhotoAlbum { w } else { cover_height(titles[0].kind, w) };
    let heading = match d.item.kind {
        ItemKind::Person => tr("Films and series"),
        ItemKind::MusicArtist => tr("Albums"),
        ItemKind::PhotoAlbum => tr("In this album"),
        _ => tr("In this collection"),
    };
    out.gap(14.0).child(row().pl(room.left()).child(text(heading).font(font::HEADING).color(s.theme.text))).child(
        col()
            .key("titles")
            .w_full()
            .pl(room.left())
            .pr(room.gutter)
            .gap(GAP)
            .virtual_grid(
                titles.len(),
                (w, h + CAPTION),
                |s: &Ui, i| format!("title:{}", of(s, i).map(|x| x.id.as_str()).unwrap_or_default()).into(),
                move |s: &Ui, i| {
                    let Some(x) = of(s, i) else { return el() };
                    let open = x.clone();
                    acts(Tile::poster(s, x, w).build(s, w, h), x)
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.enter(&open, tx))
                },
            )
            .virtual_grid_cols(cols)
            .virtual_overscan(0.75, 1.0),
    )
}

/// What is in a playlist, in its order. Pressing one plays from there on.
fn tracks(room: Room, count: usize, h: f32) -> El {
    let w = room.content();
    col()
        .key("tracks")
        .w_full()
        .pl(room.left())
        .pr(room.gutter)
        .virtual_grid(
            count,
            (w, h),
            // One item can be in there twice.
            |s: &Ui, i| {
                let entry = of(s, i).map(|x| x.playlist_item_id.as_deref().unwrap_or(&x.id));
                format!("track-{i}-{}", entry.unwrap_or_default()).into()
            },
            move |s: &Ui, i| {
                let Some(x) = of(s, i) else { return el() };
                track(s, x, i, count, w, h)
            },
        )
        .virtual_grid_cols(1)
        .virtual_overscan(0.75, 1.0)
}

fn track(s: &Ui, x: &Item, i: usize, count: usize, w: f32, h: f32) -> El {
    let line = if x.kind == ItemKind::Audio { song_line(s, x, i) } else { film_line(s, x, i, h) };
    row().w(w).h(h).gap(6.0).items_center().child(acts(line, x)).children(track_buttons(s, x, i, count, w))
}

fn song_line(s: &Ui, x: &Item, i: usize) -> El {
    let on_album = s.detail.as_ref().is_some_and(|d| d.item.kind == ItemKind::MusicAlbum);
    let several = s.detail.iter().flat_map(|d| d.titles.iter().flatten()).any(|t| t.parent_index_number > Some(1));
    let lead =
        if on_album { Lead::Number(x.index_number) } else { Lead::Cover(art::poster_of(x, 44.0 * s.density.get())) };
    let mut under = format::artists(x);
    // On an album the artist is news only where it is somebody else as well.
    if on_album && x.album_artist.as_ref() == Some(&under) {
        under.clear();
    }
    if on_album && several {
        let disc = trf!("Disc {n}", n = x.parent_index_number.unwrap_or(1));
        under = if under.is_empty() { disc } else { format!("{disc}  ·  {under}") };
    }
    song(s, format!("play-track-{i}"), lead, &x.name, &under, x.runtime_seconds(), &x.id)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.play_track(i, tx))
}

fn film_line(s: &Ui, x: &Item, i: usize, h: f32) -> El {
    let t = &s.theme;
    let detail = match x.kind {
        ItemKind::Episode => {
            [format::episode_number(x), Some(x.name.clone())].into_iter().flatten().collect::<Vec<_>>().join("  ")
        }
        _ => x.production_year.map(|y| y.to_string()).unwrap_or_default(),
    };
    let still = art::wide_of(x, 107.0 * s.density.get());
    let time = x.runtime_seconds().map(format::runtime).unwrap_or_default();
    row()
        .key(format!("play-track-{i}"))
        .role("button")
        .label(trf!("Play {name}, {under}", name = format::title(x), under = detail))
        .h(h - 8.0)
        .px(4.0)
        .gap(16.0)
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .radius(12.0)
        .hover(t.text.alpha(0.06))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.play_track(i, tx))
        .child(picture(s, still.as_ref(), 107.0, 60.0, x.kind).clip_rounded(8.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(format::title(x).to_owned()).font(font::CARD).color(t.text).truncate())
                .child(text(detail).font(font::META).color(t.faint).truncate()),
        )
        .child(text(time).font(font::META).color(t.faint))
}

fn track_buttons(s: &Ui, x: &Item, i: usize, count: usize, w: f32) -> Vec<El> {
    let t = &s.theme;
    let mut out = Vec::new();
    // Only the server's own list knows the places, so there is no editing without it.
    if x.playlist_item_id.is_some() {
        let step = |key: &str, glyph, label: &str, can: bool, to: usize| {
            let step = round(s, &format!("{key}-{i}"), glyph, label, false).size(38.0, 38.0).fill(t.text.alpha(0.0));
            if can { step.on_press(move |s: &mut Ui| s.move_track(i, to)) } else { step.disabled(true).opacity(0.25) }
        };
        if !room_is_tight(w) {
            out.push(step("track-up", &UP, tr("Move up"), i > 0, i.saturating_sub(1)));
            out.push(step("track-down", &DOWN, tr("Move down"), i + 1 < count, i + 1));
        }
        out.push(
            round(s, &format!("track-out-{i}"), &CLOSE, tr("Remove from this playlist"), false)
                .size(38.0, 38.0)
                .fill(t.text.alpha(0.0))
                .on_press(move |s: &mut Ui| s.remove_track(i)),
        );
    }
    out
}

fn room_is_tight(w: f32) -> bool {
    w < 520.0
}

impl Ui {
    fn play_track(&mut self, i: usize, tx: &mut Tx) {
        let Some(all) = self.detail.as_ref().and_then(|d| d.titles.as_ref()) else { return };
        // What can't be played is left out, which moves the ones after it.
        let at = all.iter().take(i).filter(|x| x.kind.is_playable()).count();
        if all.get(i).is_some_and(|x| x.kind.is_playable()) {
            let all = all.iter().filter(|x| x.kind.is_playable()).cloned().collect();
            self.play_all(all, at, false, tx);
        }
    }

    /// Shows the change at once; the server's answer follows and has the last word.
    fn edit_playlist(&mut self, i: usize, edit: impl FnOnce(&mut Vec<Item>, String) -> PlaylistEdit) {
        let Some(d) = &mut self.detail else { return };
        let Some(titles) = &mut d.titles else { return };
        let Some(entry) = titles.get(i).and_then(|x| x.playlist_item_id.clone()) else { return };
        let edit = edit(titles, entry);
        self.engine.send(Command::EditPlaylist { id: d.item.id.clone(), edit });
    }

    fn move_track(&mut self, i: usize, to: usize) {
        self.edit_playlist(i, |all, entry| {
            let item = all.remove(i);
            all.insert(to.min(all.len()), item);
            PlaylistEdit::Move { entry, to }
        });
    }

    fn remove_track(&mut self, i: usize) {
        self.edit_playlist(i, |all, entry| {
            all.remove(i);
            PlaylistEdit::Remove(entry)
        });
    }
}

fn seasons(s: &Ui, room: Room, d: &Detail) -> El {
    let season = s.season.clone().unwrap_or_default();
    let here: Vec<&Item> = in_season(d, &season).collect();
    let w = room.wide().min(320.0);
    let h = w * 9.0 / 16.0;
    // `choices` compares its values, and an index does that more cheaply than an id.
    let names: Vec<(usize, &str)> = d.seasons.iter().enumerate().map(|(n, x)| (n, x.name.as_str())).collect();
    let chosen = d.seasons.iter().position(|x| x.id == season).unwrap_or(usize::MAX);
    let chosen = choices(s, "season", tr("Season"), &names, chosen, |s, n, _| {
        s.season = s.detail.as_ref().and_then(|d| Some(d.seasons.get(n)?.id.clone()));
    });
    let along = arrows(s, room, &format!("episodes-{season}"), here.len(), w);
    let of = |s: &Ui, i: usize| {
        let d = s.detail.as_ref()?;
        in_season(d, s.season.as_deref().unwrap_or_default()).nth(i).cloned()
    };
    let list = shelf(
        s,
        room,
        &format!("episodes-{season}"),
        None,
        here.len(),
        (w, h + CAPTION),
        move |s, i| format!("episode:{}", of(s, i).map(|x| x.id).unwrap_or_default()).into(),
        move |s, i| {
            let Some(x) = of(s, i) else { return el() };
            let id = x.id.clone();
            let mut tile = Tile::episode(s, &x, w);
            tile.current = s.detail.as_ref().is_some_and(|d| d.item.id == x.id);
            acts(tile.build(s, w, h), &x).on_press(move |s: &mut Ui, tx: &mut Tx| {
                // Its own page has the summary; from there it plays with one more press.
                s.open(Page::Detail(id.clone()), tx);
            })
        },
    );
    col()
        .mb(18.0)
        .child(
            row()
                .pl(room.left())
                .pr(room.gutter)
                .justify_between()
                .items_center()
                .child(row().grow(1.0).min_w(0.0).child(chosen))
                .children(along),
        )
        .child(list)
}

fn in_season<'a>(d: &'a Detail, season: &'a str) -> impl Iterator<Item = &'a Item> {
    d.episodes.iter().filter(move |e| e.season_id.as_deref() == Some(season))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_trailer_goes_first_and_only_web_addresses_count() {
        let link = |url: &str| jellyvision_core::api::Link { url: Some(url.into()), name: None };
        let mut d = Detail::default();
        assert_eq!(trailer(&d), None);
        d.item.remote_trailers = vec![link("file:///C:/Windows/notepad.exe"), link("ms-settings:")];
        assert_eq!(trailer(&d), None);
        d.item.remote_trailers.push(link("https://example.com/trailer"));
        assert_eq!(trailer(&d), Some(Trailer::Elsewhere("https://example.com/trailer".into())));
        let own = Item { kind: ItemKind::Trailer, ..Item::default() };
        d.extras = vec![Item { extra_type: Some("Interview".into()), ..Item::default() }, own.clone()];
        assert_eq!(trailer(&d), Some(Trailer::Here(Box::new(own))));
    }
}
