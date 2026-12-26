//! What can be done with a title without opening it: a right click, the Menu key, a long press or
//! X on a controller.

use crate::icons::*;
use crate::lang::tr;
use crate::parts::Room;
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::api::PlayHow;
use jellyvision_core::{Gather, Item, ItemKind};
use rune::{Align, Color, Cursor, El, Icon, PointerPress, ScrollSpec, Side, Transition, Tx, col, el, icon, row, text};

/// The open menu.
pub(crate) struct Acting {
    item: Item,
    at: PointerPress,
}

/// Gives a card or a line its menu.
pub(crate) fn acts(what: El, item: &Item) -> El {
    let item = item.clone();
    what.on_secondary_press(move |s: &mut Ui, at, tx| {
        s.acting = Some(Acting { item: item.clone(), at });
        tx.focus_when_shown("act-first", tx.focus_visible());
    })
}

type Act = Box<dyn Fn(&mut Ui, &Item, &mut Tx)>;

fn known(s: &Ui, item: &Item) -> Vec<(&'static Icon, &'static str, Act)> {
    let kind = item.kind;
    let mut out: Vec<(&'static Icon, &'static str, Act)> = Vec::new();
    let mut add = |glyph, label, act: fn(&mut Ui, &Item, &mut Tx)| out.push((glyph, label, Box::new(act) as Act));
    let begun = item.progress() > 0.0;
    if kind.is_playable() {
        // A library's cards don't say where they were left, and a group has to be told.
        let known = item.user_data.playback_position_ticks > 0 || !s.is_shared();
        if !begun || known {
            add(&PLAY, if begun { tr("Resume") } else { tr("Play") }, |s, i, tx| s.play(i, false, tx));
        }
        if begun {
            add(&RESTART, tr("Start over"), |s, i, tx| s.play(i, true, tx));
        }
        // Behind what has no end, nothing ever has its turn.
        if s.watching.as_ref().is_some_and(|w| !w.live) {
            add(&QUEUE, tr("Play next"), |s, i, tx| s.play_these(vec![i.clone()], 0, 0.0, PlayHow::Next, tx));
            add(&QUEUE, tr("Add to the queue"), |s, i, tx| s.play_these(vec![i.clone()], 0, 0.0, PlayHow::Last, tx));
        }
    }
    if kind == ItemKind::MusicArtist {
        add(&PLAY, tr("Play all"), |s, i, _| s.gather(Gather::By(i.id.clone()), false));
    }
    if kind.is_music() {
        add(&MIX, tr("Mix"), |s, i, _| s.gather(Gather::Mix(i.id.clone()), false));
    }
    if kind != ItemKind::Trailer {
        add(&FOLDER, tr("Open"), |s, i, tx| s.enter(i, tx));
    }
    if kind == ItemKind::Episode && item.series_id.is_some() {
        add(&SERIES, tr("Go to the series"), |s, i, tx| {
            if let Some(id) = &i.series_id {
                s.open(Page::Detail(id.clone()), tx);
            }
        });
    }
    if kind == ItemKind::Audio && item.album_id.is_some() {
        add(&MUSIC, tr("Go to the album"), |s, i, tx| {
            if let Some(id) = &i.album_id {
                s.open(Page::Detail(id.clone()), tx);
            }
        });
    }
    let photos = matches!(kind, ItemKind::Photo | ItemKind::PhotoAlbum);
    if kind != ItemKind::Person && !kind.is_music() && !photos {
        let label = crate::format::mark(item);
        add(&CHECK, label, |s, i, _| s.toggle_played(i));
    }
    let loved = item.user_data.is_favorite;
    add(
        if loved { &HEART_FULL } else { &HEART },
        if loved { tr("Remove from favourites") } else { tr("Add to favourites") },
        |s, i, _| s.toggle_favorite(i),
    );
    if !matches!(kind, ItemKind::Person | ItemKind::Playlist) {
        add(&PLAYLIST, tr("Add to a playlist"), |s, i, tx| s.add_to_playlist(i, tx));
    }
    if kind != ItemKind::Person && kind != ItemKind::Book && !photos {
        add(&CAST, tr("Play on another device"), |s, i, tx| s.cast(Some(i.clone()), tx));
    }
    out
}

pub(crate) fn menu(s: &Ui, room: Room, acting: &Acting) -> El {
    let t = &s.theme;
    let w = 264.0_f32.min(room.w - 24.0);
    let lines = known(s, &acting.item).into_iter().enumerate().map(|(n, (glyph, label, act))| {
        row()
            .key(if n == 0 { "act-first".to_owned() } else { format!("act-{label}") })
            .role("menuitem")
            .label(label)
            .w_full()
            .h(42.0)
            .px(12.0)
            .gap(12.0)
            .items_center()
            .radius(10.0)
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .focus_ring(2.5, -2.0, t.accent)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui, tx: &mut Tx| {
                if let Some(a) = s.acting.take() {
                    act(s, &a.item, tx);
                }
            })
            .child(icon(glyph, 19.0).color(t.soft))
            .child(text(label).font(font::CARD).color(t.text).truncate())
    });
    let title = crate::format::title(&acting.item).to_owned();
    let menu = col()
        .key("acts")
        .role("menu")
        .label(title.clone())
        .anchored_rect_fit([acting.at.x, acting.at.y, 0.0, 0.0], Side::Bottom, Align::Start, 4.0)
        .w(w)
        .padding(8.0)
        .radius(16.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(8.0, 32.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.acting = None)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .transition(Transition::opacity())
        .child(row().h(32.0).px(12.0).items_center().child(text(title).font(font::META).color(t.faint).truncate()))
        .child(col().w_full().min_h(0.0).shrink().scroll(ScrollSpec { stick_bottom: false }).children(lines));
    el().key("acts-over").child(menu)
}
