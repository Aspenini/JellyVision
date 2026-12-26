use super::scroller;
use crate::acts::acts;
use crate::icons::*;
use crate::parts::{CAPTION, Room, Tile, cover_height, empty, shelf};
use crate::state::{Page, Results, Ui};
use crate::typing::{Field, opener, ways_out};
use jellyvision_core::{Item, ItemKind};
use rune::{Align, El, TextStyle, Tx, col, el, icon, row, text_input};

/// Results in the order they are shown, each with its heading.
const GROUPS: [(&str, &[ItemKind]); 9] = [
    ("Films", &[ItemKind::Movie, ItemKind::Video, ItemKind::MusicVideo]),
    ("Series", &[ItemKind::Series]),
    ("Episodes", &[ItemKind::Episode]),
    ("Artists", &[ItemKind::MusicArtist]),
    ("Albums", &[ItemKind::MusicAlbum]),
    ("Songs", &[ItemKind::Audio]),
    ("Collections", &[ItemKind::BoxSet]),
    ("Playlists", &[ItemKind::Playlist]),
    ("People", &[ItemKind::Person]),
];

fn group(s: &Ui, n: usize) -> impl Iterator<Item = &Item> {
    s.results.iter().flat_map(|r| &r.items).filter(move |i| GROUPS[n].1.contains(&i.kind))
}

pub(super) fn view(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let style = TextStyle::new(22.0, 520.0);
    let field = row()
        .h(60.0)
        .w((room.content()).min(720.0))
        .pl(20.0)
        .pr(7.0)
        .gap(13.0)
        .items_center()
        .radius(16.0)
        .fill(t.text.alpha(0.08))
        .child(icon(&SEARCH, 22.0).color(t.faint))
        .child(
            ways_out(text_input(&s.query, style), Field::Search)
                .key("search-field")
                .label("Search")
                .single_line()
                .h(60.0)
                .grow(1.0)
                .align_y(Align::Center)
                .color(t.text)
                .placeholder("Films, series, music, people", t.faint)
                .on_edit(|s: &mut Ui| &mut s.query)
                .on_input_change(|s: &mut Ui, _| s.search_changed()),
        )
        .child(opener(s, "search-field", Field::Search));
    let mut page = scroller(s, room, Page::Search.key()).child(row().pl(room.left()).pt(34.0).pb(28.0).child(field));
    let below = |message: El| row().pl(room.left()).pt(24.0).child(message);

    let Some(Results { query, items, searching }) = &s.results else {
        return page.child(below(empty(
            s,
            "Find something to watch",
            "Without the server, search still finds what is stored on this computer.",
        )));
    };
    if items.is_empty() && *searching {
        return page.child(below(empty(s, &format!("Looking for “{query}”"), "Asking the server.")));
    }
    if items.is_empty() {
        return page.child(below(empty(
            s,
            &format!("Nothing matches “{query}”"),
            "Try fewer letters, or part of another word from the title.",
        )));
    }
    for (n, (title, kinds)) in GROUPS.iter().enumerate() {
        let count = group(s, n).count();
        if count == 0 {
            continue;
        }
        let wide = kinds.contains(&ItemKind::Episode);
        let w = if wide { room.wide().min(300.0) } else { room.poster() };
        let h = if wide { w * 9.0 / 16.0 } else { cover_height(kinds[0], w) };
        page = page.child(
            shelf(
                s,
                room,
                // Other results are another row, not the same one scrolled along.
                &format!("results-{n}-{query}"),
                Some((title, None)),
                count,
                (w, h + CAPTION),
                move |s, i| format!("result:{}", group(s, n).nth(i).map(|x| x.id.as_str()).unwrap_or_default()).into(),
                move |s, i| {
                    let Some(item) = group(s, n).nth(i) else { return el() };
                    let id = item.id.clone();
                    let tile = if wide { Tile::wide(s, item, w) } else { Tile::poster(s, item, w) };
                    let song = (item.kind == ItemKind::Audio).then(|| item.clone());
                    acts(tile.build(s, w, h), item).on_press(move |s: &mut Ui, tx: &mut Tx| match &song {
                        Some(song) => s.play(song, true, tx),
                        None => s.open(Page::Detail(id.clone()), tx),
                    })
                },
            )
            .mb(18.0),
        );
    }
    page.child(col().h(room.foot()))
}
