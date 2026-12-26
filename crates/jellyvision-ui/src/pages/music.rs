//! Music that plays while something else is on screen: the bar below every page, and the page
//! with the words and the queue that it opens into.

use super::player::{control, queue_head, queue_lines, scrub, volume, white};
use crate::art;
use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{Room, picture};
use crate::queue::Repeat;
use crate::state::Ui;
use crate::theme::font;
use crate::watch::Watching;
use jellyvision_core::{ImageRef, Item, ItemKind};
use jellyvision_player::Phase;
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Transition, Tx, col, el, row, text};
use std::f32::consts::PI;

/// What the bar takes of a page's height, the gap below it included.
pub(super) const BAR: f32 = 84.0;

fn toggle(w: &Watching, key: &str, size: f32) -> El {
    let paused = w.status.paused || w.status.phase == Phase::Ended;
    control(key, if paused { &PLAY } else { &PAUSE }, if paused { tr("Play") } else { tr("Pause") }, size)
        .on_press(|s: &mut Ui, tx: &mut Tx| s.toggle_pause(tx))
}

fn cover(s: &Ui, item: &Item, size: f32) -> El {
    picture(s, art::poster_of(item, size * s.density.get()).as_ref(), size, size, ItemKind::Audio)
}

fn shuffle(s: &Ui) -> Option<El> {
    let q = s.queue.as_ref()?;
    let button = control("music-shuffle", &SHUFFLE, tr("Shuffle"), 40.0).on_press(Ui::toggle_shuffle);
    Some(if q.is_shuffled() { button.fill(white(0.24)) } else { button })
}

fn repeat(s: &Ui) -> Option<El> {
    let q = s.queue.as_ref()?;
    let (glyph, label) = match q.repeat {
        Repeat::Off => (&REPEAT, tr("Repeat: off")),
        Repeat::All => (&REPEAT, tr("Repeat: all")),
        Repeat::One => (&REPEAT_ONE, tr("Repeat: this one")),
    };
    let button = control("music-repeat", glyph, label, 40.0).on_press(Ui::cycle_repeat);
    Some(if q.repeat == Repeat::Off { button } else { button.fill(white(0.24)) })
}

fn previous() -> El {
    control("music-previous", &PREVIOUS, tr("Previous"), 44.0).on_press(|s: &mut Ui, tx: &mut Tx| s.play_previous(tx))
}

fn next(s: &Ui) -> El {
    let next = control("music-next", &NEXT, tr("Next"), 44.0);
    match s.next_item() {
        Some(_) => next.on_press(|s: &mut Ui, tx: &mut Tx| s.play_next(tx)),
        None => next.disabled(true).opacity(0.3),
    }
}

/// Along the bottom, whichever page is open.
pub(super) fn bar(s: &Ui, w: &Watching, room: Room) -> El {
    let item = w.shown();
    let width = room.w - room.rail - 24.0;
    let roomy = width > 820.0;
    let (time, duration) = (w.time(), w.duration());
    let part = if duration > 0.0 { (time / duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let under = w.error.clone().unwrap_or_else(|| format::artists(item));
    let what = row()
        .key("music-open")
        .role("button")
        .label(trf!("Now playing: {name}, {under}", name = item.name, under = under))
        .h(56.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .focusable(true)
        .focus_ring(2.5, 0.0, white(0.95))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut Ui| s.listening = true)
        .child(cover(s, item, 48.0).clip_rounded(7.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(item.name.clone()).font(font::CARD).color(white(1.0)).truncate())
                .child(text(under).font(font::META).color(white(0.68)).truncate()),
        );
    let mut out = row()
        .key("music-bar")
        .role("group")
        .label(tr("Music"))
        .pin(Some(room.rail + 12.0), None, None, Some(if room.narrow() { 80.0 } else { 12.0 }))
        .size(width, 68.0)
        .px(10.0)
        .gap(4.0)
        .items_center()
        .clip_rounded(16.0)
        .fill(Color::srgb(0x1C1E25))
        .border(1.0, white(0.1))
        .shadow(8.0, 28.0, Color::srgb(0).alpha(0.4))
        .transition(Transition::opacity().combined(Transition::offset(0.0, 20.0)))
        .child(what)
        .child(previous())
        .child(toggle(w, "music-toggle", 48.0))
        .child(next(s));
    if roomy {
        let times = format!("{}  /  {}", format::clock(time), format::clock(duration));
        out = out
            .child(row().w(112.0).justify_center().child(text(times).font(font::TIME).color(white(0.75))))
            .children(shuffle(s))
            .children(repeat(s))
            .child(volume(s, w));
    }
    out.child(
        control("music-stop", &CLOSE, tr("Stop the music"), 40.0)
            .on_press(|s: &mut Ui, tx: &mut Tx| s.stop_watching(tx)),
    )
    .child(el().pin(Some(0.0), None, None, Some(0.0)).size(width * part, 3.0).fill(white(0.85)).a11y_hidden())
}

/// The whole window for what is playing.
pub(super) fn full(s: &Ui, w: &Watching, room: Room) -> El {
    let t = &s.theme;
    let item = w.shown();
    let wide = room.w >= 900.0;
    let edge = room.gutter.max(24.0);
    let inner = room.w - edge * 2.0;
    let side = if wide { (inner * 0.4).min(520.0) } else { inner };
    let art = if wide { side.min(room.h - 370.0) } else { (room.h * 0.34).min(side) }.clamp(120.0, 520.0);
    let loved = item.clone();
    let favorite = item.user_data.is_favorite;
    let error = w.error.as_ref().map(|e| text(e.clone()).font(font::BODY).color(white(0.8)).max_w(side).wrap());
    let playing = col()
        .w(side)
        .gap(14.0)
        .items_center()
        .child(cover(s, item, art).clip_rounded(14.0))
        .child(
            row()
                .w(side)
                .gap(10.0)
                .items_center()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(item.name.clone()).font(font::PAGE).color(white(1.0)).truncate())
                        .child(text(format::artists(item)).font(font::CARD).color(white(0.75)).truncate())
                        .child(
                            text(item.album.clone().unwrap_or_default()).font(font::META).color(white(0.55)).truncate(),
                        ),
                )
                .child(
                    control(
                        "music-favorite",
                        if favorite { &HEART_FULL } else { &HEART },
                        if favorite { tr("Remove from favourites") } else { tr("Add to favourites") },
                        44.0,
                    )
                    .on_press(move |s: &mut Ui| s.toggle_favorite(&loved)),
                ),
        )
        .children(error)
        .child(scrub(s, w, side, false))
        .child(
            row()
                .w(side)
                .justify_between()
                .child(text(format::clock(w.time())).font(font::TIME).color(white(0.7)))
                .child(text(format::clock(w.duration())).font(font::TIME).color(white(0.7))),
        )
        .child(
            row()
                .gap(10.0)
                .items_center()
                .children(shuffle(s))
                .child(previous())
                .child(toggle(w, "player-toggle", 62.0))
                .child(next(s))
                .children(repeat(s)),
        )
        .child(volume(s, w));
    let space = if wide { room.h - 96.0 } else { 420.0 };
    let panel = panel(s, w, if wide { inner - side - 64.0 } else { inner }, space);
    let body = if wide {
        row().w(inner).h(room.h - 40.0).gap(64.0).items_center().child(playing).child(panel)
    } else {
        col().w(inner).gap(28.0).pt(64.0).pb(32.0).child(playing).child(panel)
    };
    let back = control("music-close", &DOWN, tr("Back to the pages"), 46.0).on_press(|s: &mut Ui| s.listening = false);
    let ground = Color::srgb(0x0D0E13);
    el().key("music-page")
        .role("region")
        .label(tr("Now playing"))
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .linear_gradient(PI, [(0.0, ground.mix(t.accent, 0.08)), (1.0, ground)])
        .transition(Transition::opacity().combined(Transition::offset(0.0, 24.0)))
        .child(
            col()
                .key("music-scroll")
                .size(room.w, room.h)
                .px(edge)
                .py(20.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(body),
        )
        .child(back.pin(Some(edge - 10.0), Some(16.0), None, None))
}

/// The words, or what comes next.
fn panel(s: &Ui, w: &Watching, width: f32, height: f32) -> El {
    let words = !w.lyrics.is_empty();
    let shown = words && s.words;
    let tab = |key: &str, name: &str, on: bool, words: bool| {
        row()
            .key(key.to_owned())
            .role("tab")
            .a11y_selected(on)
            .label(name.to_owned())
            .h(36.0)
            .px(15.0)
            .center()
            .radius(18.0)
            .fill(white(if on { 0.92 } else { 0.1 }))
            .focusable(true)
            .focus_ring(2.5, 2.0, white(0.95))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui| s.words = words)
            .child(text(name.to_owned()).font(font::META).color(if on { Color::srgb(0) } else { white(0.9) }))
    };
    let tabs = row().gap(6.0).children(words.then(|| tab("music-words", tr("Lyrics"), shown, true))).child(tab(
        "music-queue",
        tr("Queue"),
        !shown,
        false,
    ));
    let list = col().scroll(ScrollSpec { stick_bottom: false }).w(width).h(height - 60.0);
    let list = if shown {
        let now = w.line_now();
        list.key("lyrics").gap(4.0).py(if height > 500.0 { height * 0.3 } else { 8.0 }).children(
            w.lyrics.iter().enumerate().map(|(n, (at, line))| {
                let on = now == Some(n) || at.is_none();
                let words = text(if line.trim().is_empty() { "·  ·  ·".to_owned() } else { line.clone() })
                    .font(TextStyle::new(23.0, 640.0).lh(30.0))
                    .color(white(if on { 1.0 } else { 0.42 }))
                    .max_w(width - 24.0)
                    .wrap();
                let out = row().key(format!("lyric-{n}")).px(12.0).py(6.0).radius(10.0).child(words);
                match *at {
                    Some(at) => out
                        .role("button")
                        .label(line.clone())
                        .hover(white(0.07))
                        .focusable(true)
                        .focus_ring(2.5, -2.0, white(0.95))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut Ui| s.seek(at, true)),
                    None => out,
                }
            }),
        )
    } else {
        match &s.queue {
            Some(q) => list.key("music-list").children(queue_lines(q)),
            None => list.key("music-list").child(text(tr("Only this song")).font(font::BODY).color(white(0.6))),
        }
    };
    let count = s.queue.as_ref().filter(|_| !shown).map(queue_head);
    col()
        .key("music-panel")
        .w(width)
        .h(height)
        .gap(12.0)
        .child(row().w(width).h(40.0).justify_between().items_center().child(tabs).children(count))
        .child(list)
}

/// What stands before a song's name.
pub(super) enum Lead {
    Number(Option<i32>),
    Cover(Option<ImageRef>),
}

/// A song in a list on a page.
pub(super) fn song(s: &Ui, key: String, lead: Lead, name: &str, under: &str, seconds: Option<f64>, id: &str) -> El {
    let t = &s.theme;
    let playing = s.watching.as_ref().is_some_and(|w| w.id == id);
    let lead = match lead {
        Lead::Number(n) => row().size(40.0, 40.0).center().child(if playing {
            rune::icon(&AUDIO, 18.0).color(t.accent)
        } else {
            text(n.map(|n| n.to_string()).unwrap_or_default()).font(font::TIME).color(t.faint)
        }),
        Lead::Cover(image) => picture(s, image.as_ref(), 44.0, 44.0, ItemKind::Audio).clip_rounded(7.0),
    };
    row()
        .key(key)
        .role("button")
        .label(trf!("Play {name}, {under}", name = name, under = under))
        .px(6.0)
        .gap(14.0)
        .grow(1.0)
        .min_w(0.0)
        .h(56.0)
        .items_center()
        .radius(12.0)
        .hover(t.text.alpha(0.06))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .child(lead)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(name.to_owned()).font(font::CARD).color(if playing { t.accent } else { t.text }).truncate())
                .children(
                    (!under.is_empty()).then(|| text(under.to_owned()).font(font::META).color(t.faint).truncate()),
                ),
        )
        .children(seconds.map(|x| text(format::clock(x)).font(font::TIME).color(t.faint)))
}
