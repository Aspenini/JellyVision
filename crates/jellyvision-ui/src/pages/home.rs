use super::scroller;
use crate::acts::acts;
use crate::format;
use crate::icons::*;
use crate::parts::{CAPTION, Room, Tile, button, cover_height, empty, facts, scenery, shelf};
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::{HomeRowKind, Item, ItemKind, Network};
use rune::{El, Tx, col, el, row, text};

pub(super) fn view(s: &Ui, room: Room) -> El {
    let page = el().key("home").pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h);
    let Some(rows) = &s.home else { return page };
    if rows.is_empty() {
        let message = if s.network == Network::Offline {
            empty(
                s,
                "The server can't be reached",
                "Nothing has been stored on this computer yet. This page fills in as soon as the server answers.",
            )
        } else {
            empty(s, "Nothing here yet", "Films and series show up here once your server has some in its libraries.")
        };
        return page.child(row().pl(room.left()).pt(room.h * 0.35).child(message));
    }
    let top = (room.h * if room.narrow() { 0.62 } else { 0.6 }).clamp(330.0, 860.0);
    let mut body = scroller(s, room, Page::Home.key()).child(
        col()
            .h(top)
            .w_full()
            .pl(room.left())
            .pr(room.gutter)
            .pb(26.0)
            .justify_end()
            .children(s.spotlight.shown.as_ref().map(|i| spotlight(s, room, i))),
    );
    for (n, r) in rows.iter().enumerate() {
        let wide = r.kind != HomeRowKind::Latest;
        let w = if wide { room.wide() } else { room.poster() };
        let kind = r.items.first().map_or(ItemKind::Movie, |i| i.kind);
        let h = if wide { w * 9.0 / 16.0 } else { cover_height(kind, w) };
        let (key, title, more) = match r.kind {
            HomeRowKind::Resume => ("resume".to_owned(), "Continue watching".to_owned(), None),
            HomeRowKind::NextUp => ("next".to_owned(), "Next up".to_owned(), None),
            HomeRowKind::Latest => (
                format!("latest-{}", r.library),
                format!("New in {}", r.library_name),
                Some(Page::Library(r.library.clone())),
            ),
        };
        let prefix = key.clone();
        let item = move |s: &Ui, i: usize| s.home.as_ref().and_then(|rows| rows.get(n)?.items.get(i)).cloned();
        let cards = shelf(
            s,
            room,
            &key,
            Some((&title, more)),
            r.items.len(),
            (w, h + CAPTION),
            move |s, i| {
                let id =
                    s.home.as_ref().and_then(|rows| Some(rows.get(n)?.items.get(i)?.id.as_str())).unwrap_or_default();
                format!("{prefix}:{id}").into()
            },
            move |s, i| {
                let Some(it) = item(s, i) else { return el() };
                let tile = if wide { Tile::wide(s, &it, w) } else { Tile::poster(s, &it, w) };
                let (hovered, focused, id) = (it.clone(), it.clone(), it.id.clone());
                acts(tile.build(s, w, h), &it)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
                    .on_hover_change(move |s: &mut Ui, inside, tx| {
                        if inside {
                            s.consider(&hovered, false, tx);
                        } else {
                            tx.live_only();
                        }
                    })
                    .on_focus_change(move |s: &mut Ui, focus, tx| {
                        if focus {
                            s.consider(&focused, true, tx);
                        }
                    })
            },
        );
        body = body.child(cards.mb(20.0));
    }
    page.child(scenery(s, room, s.spotlight.shown.as_ref())).child(body.child(el().h(room.foot())))
}

fn spotlight(s: &Ui, room: Room, item: &Item) -> El {
    let t = &s.theme;
    let small = room.w < 1000.0;
    let w = (room.content() * if room.narrow() { 1.0 } else { 0.6 }).min(720.0);
    let mut out = col().key(format!("spotlight-{}", item.id)).w(w).gap(14.0).child(
        text(format::title(item).to_owned())
            .font(if small { font::HERO_SMALL } else { font::HERO })
            .color(t.text)
            .max_w(w)
            .wrap()
            .max_lines(2),
    );
    out = out.child(facts(t, format::facts(item)));
    if let Some(overview) = item.overview.as_deref().filter(|o| !o.is_empty() && room.h > 560.0) {
        out =
            out.child(text(overview.to_owned()).font(font::BODY).color(t.soft).max_w(w.min(600.0)).wrap().max_lines(3));
    }
    let (playable, open) = (item.clone(), item.id.clone());
    let label = match (item.kind, format::left(item)) {
        (_, Some(left)) => format!("Resume  ·  {left}"),
        (ItemKind::Episode, None) => format!("Play {}", format::episode_number(item).unwrap_or_default()),
        _ => "Play".into(),
    };
    let mut buttons = row().gap(10.0).mt(6.0);
    if item.kind.is_playable() {
        buttons = buttons.child(
            button(s, "play", Some(&PLAY), label, true)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.play(&playable, false, tx)),
        );
    }
    out.child(
        buttons.child(
            button(s, "about", None, "Details", false)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(open.clone()), tx)),
        ),
    )
}
