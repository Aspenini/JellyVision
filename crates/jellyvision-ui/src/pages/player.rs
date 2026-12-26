use super::{live, more};
use crate::art;
use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::Room;
use crate::queue::{Queue, Repeat};
use crate::state::Ui;
use crate::theme::font;
use crate::watch::{Menu, Pick, Watching};
use jellyvision_core::ItemKind;
use jellyvision_player::{Phase, TrackKind};
use rune::{Color, Cursor, Drag, El, Icon, Phase as Press, SurfaceFit, Transition, Tx, col, el, icon, row, text};
use std::f32::consts::PI;

pub(crate) const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// The player is dark whatever the theme: it belongs to the film.
pub(crate) fn white(alpha: f32) -> Color {
    Color::srgb(0xFFFFFF).alpha(alpha)
}

pub(super) fn view(s: &Ui, w: &Watching, room: Room, full: bool) -> El {
    let px = |points: f32| (points * s.density.get()).round().max(1.0) as u32;
    s.video.set_output_size(px(room.w), px(room.h));
    let mut out = el()
        .key("player")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0))
        .on_pointer_move_local(|s: &mut Ui, _, tx| s.show_controls(tx))
        .on_wheel(|s: &mut Ui, wheel, tx| {
            s.set_volume(s.config.volume + f64::from(wheel.dy * 0.05).clamp(-4.0, 4.0), tx);
            true
        })
        .child(
            el().key("picture")
                .pin(Some(0.0), Some(0.0), None, None)
                .size(room.w, room.h)
                .native_surface(&*s.video.surface, SurfaceFit::Fit)
                .on_press(|s: &mut Ui, tx: &mut Tx| {
                    if s.watching.as_ref().is_some_and(|w| w.menu.is_some()) {
                        s.close_menu();
                    } else {
                        s.toggle_pause(tx);
                    }
                })
                // Its two clicks have paused and gone on again by now.
                .on_double_press(|_: &mut Ui, tx: &mut Tx| tx.toggle_full_screen()),
        );
    if let Some(why) = &w.error {
        out = out.child(failure(room, why));
    } else if w.is_waiting() {
        out = out.child(waiting(
            room,
            if w.converting || w.switching { tr("The server is converting this for playback") } else { tr("Loading") },
        ));
    } else if s.waits_for_others() {
        out = out.child(waiting(room, tr("Waiting for the others")));
    }
    if w.controls || w.error.is_some() {
        out = out.child(top(s, w, room)).child(bottom(s, w, room, full));
    }
    if s.inspecting && w.error.is_none() {
        out = out.child(more::details(s, w, room));
    }
    let lift = if w.controls { 150.0 } else { 40.0 };
    let offer = if let Some(next) = s.up_next() {
        let number = format::episode_number(next).map(|n| format!("{n}  ")).unwrap_or_default();
        let label = trf!("Next: {what}", what = format!("{number}{}", next.name));
        Some(pill("next-episode", &NEXT, label).on_press(|s: &mut Ui, tx: &mut Tx| s.play_next(tx)))
    } else {
        w.intro_end()
            .map(|end| pill("skip-intro", &NEXT, tr("Skip intro").into()).on_press(move |s: &mut Ui| s.seek(end, true)))
    };
    out.children(offer.map(|o| o.pin(None, None, Some(room.gutter), Some(lift)).max_w(room.w - room.gutter * 2.0)))
}

fn waiting(room: Room, what: &'static str) -> El {
    col()
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .center()
        .inert()
        .child(text(what).key("waiting").role("status").font(font::HEADING).color(white(0.85)))
}

fn pill(key: &str, glyph: &'static Icon, label: String) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.clone())
        .h(48.0)
        .px(20.0)
        .gap(10.0)
        .items_center()
        .radius(24.0)
        .fill(white(0.96))
        .press_scale(0.97)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .child(icon(glyph, 17.0).color(Color::srgb(0)))
        .child(text(label).font(font::BUTTON).color(Color::srgb(0)).truncate())
}

pub(crate) fn control(key: &str, glyph: &'static Icon, label: &str, size: f32) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .size(size, size)
        .center()
        .radius(size / 2.0)
        .hover(white(0.14))
        .press_scale(0.92)
        .focusable(true)
        .focus_ring(2.5, 0.0, white(0.95))
        .cursor(Cursor::Pointer)
        .child(icon(glyph, size * 0.5).color(white(1.0)))
}

fn top(s: &Ui, w: &Watching, room: Room) -> El {
    let under = w.playback.as_ref().map(|p| &p.item).filter(|i| i.series_name.is_some());
    let under = under.map(|i| format!("{}  {}", format::episode_number(i).unwrap_or_default(), i.name));
    let under = under.or_else(|| live::title_now(s, &w.id).filter(|_| w.live));
    row()
        .key("player-top")
        .pin(Some(0.0), Some(0.0), None, None)
        .w(room.w)
        .px(room.gutter)
        .pt(20.0)
        .pb(56.0)
        .gap(12.0)
        .items_center()
        .linear_gradient(PI, [(0.0, Color::srgb(0).alpha(0.72)), (1.0, Color::srgb(0).alpha(0.0))])
        .transition(Transition::opacity())
        .child(
            control("player-back", &BACK, tr("Stop and go back"), 46.0)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.stop_watching(tx)),
        )
        .child(
            col()
                .gap(2.0)
                .child(text(w.title.clone()).font(font::HEADING).color(white(1.0)).max_w(room.w * 0.7).truncate())
                .children(under.map(|u| text(u).font(font::META).color(white(0.78)).max_w(room.w * 0.7).truncate())),
        )
        .child(el().grow(1.0))
        .children((!w.live).then(|| {
            let button = control("player-together", &TOGETHER, tr("Watch together"), 46.0);
            let button = if s.is_shared() { button.fill(white(0.24)) } else { button };
            button.on_press(|s: &mut Ui, tx: &mut Tx| s.meet(tx))
        }))
}

fn bottom(s: &Ui, w: &Watching, room: Room, full: bool) -> El {
    let paused = w.status.paused || w.status.phase == Phase::Ended;
    let (time, duration) = (w.time(), w.duration());
    let inner = room.w - room.gutter * 2.0;
    let tracks = |kind| w.choices(kind).len();
    // In a narrow window the time moves up, and skipping is left to the bar.
    let compact = room.w < 760.0;
    let clock = || {
        if w.live {
            return text(tr("Live")).font(font::TIME).color(white(0.9));
        }
        let times = format!("{}  /  {}", format::clock(time), format::clock(duration));
        text(times).font(font::TIME).color(white(0.9))
    };
    let mut left = row().gap(4.0).items_center().child(
        control(
            "player-toggle",
            if paused { &PLAY } else { &PAUSE },
            if paused { tr("Play") } else { tr("Pause") },
            56.0,
        )
        .on_press(|s: &mut Ui, tx: &mut Tx| s.toggle_pause(tx)),
    );
    if s.queue.is_some() && !compact {
        left = left.child(
            control("player-previous", &PREVIOUS, tr("Previous"), 46.0)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.play_previous(tx)),
        );
    }
    if !compact && !w.live {
        left = left.child(jump("player-back-10", "−10", tr("Back 10 seconds"), -10.0)).child(jump(
            "player-on-10",
            "+10",
            tr("Forward 10 seconds"),
            10.0,
        ));
    }
    let left = left
        .children(s.next_item().map(|next| {
            let label = match next.kind {
                ItemKind::Episode if s.queue.is_none() => tr("Next episode"),
                ItemKind::TvChannel => tr("Next channel"),
                _ => tr("Next"),
            };
            control("player-next", &NEXT, label, 46.0).on_press(|s: &mut Ui, tx: &mut Tx| s.play_next(tx))
        }))
        .children((!compact).then(|| clock().ml(10.0)));
    let mut right = row().gap(4.0).items_center();
    if !compact {
        right = right.child(volume(s, w));
    }
    if tracks(TrackKind::Audio) > 0 {
        right = right.child(menu_button("player-audio", &AUDIO, tr("Audio"), Menu::Audio));
    }
    if tracks(TrackKind::Subtitle) > 0 {
        right = right.child(menu_button("player-subtitles", &SUBTITLES, tr("Subtitles"), Menu::Subtitles));
    }
    if !w.chapters().is_empty() {
        right = right.child(menu_button("player-chapters", &CHAPTERS, tr("Chapters"), Menu::Chapters));
    }
    if s.queue.is_some() {
        let label = if w.live { tr("Channels") } else { tr("Queue") };
        right = right.child(menu_button("player-queue", &QUEUE, label, Menu::Queue));
    }
    // A group has the one speed.
    if !w.live && !s.is_shared() {
        right = right.child(menu_button("player-speed", &SPEED, tr("Speed"), Menu::Speed));
    }
    right = right.child(menu_button("player-more", &SETTINGS, tr("Picture and details"), Menu::More));
    right = right.child(
        control(
            "player-full",
            if full { &WINDOWED } else { &FULL },
            if full { tr("Leave full screen") } else { tr("Full screen") },
            46.0,
        )
        .on_press(|_: &mut Ui, tx: &mut Tx| tx.toggle_full_screen()),
    );
    col()
        .key("player-bottom")
        .pin(Some(0.0), None, None, Some(0.0))
        .w(room.w)
        .px(room.gutter)
        .pt(80.0)
        .pb(20.0)
        .gap(8.0)
        .linear_gradient(PI, [(0.0, Color::srgb(0).alpha(0.0)), (1.0, Color::srgb(0).alpha(0.82))])
        .transition(Transition::opacity())
        .children(compact.then(clock))
        .children(if w.live { live::now_playing(s, &w.id, inner) } else { Some(scrub(s, w, inner, compact)) })
        .child(row().w_full().justify_between().items_center().child(left).child(right))
        .children(w.menu.map(|m| menu(s, w, m, room)))
}

fn jump(key: &str, face: &str, label: &str, by: f64) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .size(46.0, 46.0)
        .center()
        .radius(23.0)
        .hover(white(0.14))
        .press_scale(0.92)
        .focusable(true)
        .focus_ring(2.5, 0.0, white(0.95))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.skip(by, tx))
        .child(text(face.to_owned()).font(font::BUTTON).color(white(1.0)))
}

/// A track to drag along: where playback is, or how loud.
fn slider(key: &str, label: &str, w: f32, part: f32, ahead: f32, marks: Vec<El>) -> El {
    let part = part.clamp(0.0, 1.0);
    let bar = |to: f32, alpha: f32| {
        el().pin(Some(0.0), Some(12.0), None, None)
            .size((w * to.clamp(0.0, 1.0)).max(0.0), 4.0)
            .radius(2.0)
            .fill(white(alpha))
            .a11y_hidden()
    };
    el().key(key.to_owned())
        .role("slider")
        .label(label.to_owned())
        .size(w, 28.0)
        .radius(6.0)
        .focusable(true)
        .focus_ring(2.5, 0.0, white(0.95))
        .cursor(Cursor::Pointer)
        .child(bar(1.0, 0.24))
        .child(bar(ahead, 0.28))
        .child(bar(part, 1.0))
        .children(marks)
        .child(
            el().pin(Some(w * part - 7.0), Some(7.0), None, None)
                .size(14.0, 14.0)
                .radius(7.0)
                .fill(white(1.0))
                .a11y_hidden(),
        )
}

/// What is at the moment the pointer is on: its picture if the server has made some, its chapter
/// and its time.
fn preview(s: &Ui, w: &Watching, width: f32, compact: bool) -> Option<El> {
    let at = w.scrub.or(w.hover).filter(|_| w.menu.is_none() && w.duration() > 0.0)?;
    let wide = 240.0_f32.min(width * 0.5);
    let found = w.playback.as_ref().and_then(|p| art::preview(&p.item, &p.source, at, wide * s.density.get()));
    let still = found.map(|(image, t, column, row)| {
        let high = (wide * t.height as f32 / t.width as f32).round();
        let sheet = s.art.get(&s.engine, &image, s.frame.get()).map(|ready| {
            el().key("preview-sheet")
                .pin(Some(-wide * column as f32), Some(-high * row as f32), None, None)
                .size(wide * t.tile_width as f32, high * t.tile_height as f32)
                .pixels_fit(ready.pixels(), SurfaceFit::Fill)
        });
        el().key("preview-picture").size(wide, high).clip_rounded(8.0).fill(white(0.08)).children(sheet)
    });
    let chapter = w.chapters().into_iter().rev().find(|c| c.0 <= at).map(|c| c.1);
    let x = width * (at / w.duration()) as f32;
    Some(
        col()
            .key("preview")
            .pin(Some((x - wide / 2.0).clamp(0.0, width - wide)), None, None, Some(if compact { 58.0 } else { 30.0 }))
            .w(wide)
            .gap(5.0)
            .items_center()
            .inert()
            .a11y_hidden()
            .children(still)
            .children(chapter.map(|c| text(c).font(font::META).color(white(0.85)).max_w(wide).truncate()))
            .child(text(format::clock(at)).font(font::TIME).color(white(1.0))),
    )
}

pub(super) fn scrub(s: &Ui, w: &Watching, width: f32, compact: bool) -> El {
    let (time, duration) = (w.time(), w.duration());
    let part = |t: f64| if duration > 0.0 { (t / duration) as f32 } else { 0.0 };
    let gaps = w.chapters().into_iter().map(|(at, _)| part(at)).filter(|p| *p > 0.0 && *p < 1.0).map(|p| {
        el().pin(Some(width * p - 1.0), Some(12.0), None, None).size(2.0, 4.0).fill(Color::srgb(0)).a11y_hidden()
    });
    slider(
        "player-scrub",
        tr("Position"),
        width,
        part(time),
        part(w.status.buffered),
        gaps.chain(preview(s, w, width, compact)).collect(),
    )
    .range_value(time, 0.0, duration.max(1.0))
    .a11y_value(trf!("{n} of {all}", n = format::clock(time), all = format::clock(duration)))
    .on_step(|s: &mut Ui, steps, tx| s.skip(f64::from(steps) * 10.0, tx))
    .on_set_value(|s: &mut Ui, to, _| s.seek(to, true))
    .on_pointer_move_local(|s: &mut Ui, p, tx| {
        let duration = s.watching.as_ref().map_or(0.0, Watching::duration);
        s.hover(Some(f64::from((p.x / p.w).clamp(0.0, 1.0)) * duration), tx);
    })
    .on_hover_change(|s: &mut Ui, inside, tx| {
        if !inside {
            s.hover(None, tx);
        }
    })
    .on_drag(move |s: &mut Ui, d: &mut Drag, tx| {
        let Some(w) = &mut s.watching else { return };
        let to = f64::from((d.x / d.w).clamp(0.0, 1.0)) * w.duration();
        match d.phase {
            Press::Up => {
                w.scrub = None;
                // A finger that let go isn't over the bar any more, and says nothing about it.
                w.hover = None;
                if !d.cancelled() {
                    w.status.time = to;
                    s.seek(to, true);
                }
            }
            _ => {
                // Nearby pictures while the hand moves; the exact one when it lets go.
                let far = w.scrub.is_none_or(|at| (at - to).abs() > w.duration() / 400.0);
                if far {
                    w.scrub = Some(to);
                    s.seek(to, false);
                }
                tx.instant();
            }
        }
    })
}

pub(super) fn volume(s: &Ui, w: &Watching) -> El {
    let level = if w.status.muted { 0.0 } else { s.config.volume };
    row()
        .gap(6.0)
        .items_center()
        .mr(8.0)
        .child(
            control(
                "player-mute",
                if level == 0.0 { &MUTED } else { &VOLUME },
                if w.status.muted { tr("Unmute") } else { tr("Mute") },
                46.0,
            )
            .on_press(|s: &mut Ui, tx: &mut Tx| s.toggle_mute(tx)),
        )
        .child(
            slider("player-volume", tr("Volume"), 96.0, (level / 100.0) as f32, 0.0, Vec::new())
                // It would keep left and right to itself, and with them the way to what is
                // beside it. Keys and controllers have their own for the volume.
                .focusable(false)
                .range_value(level, 0.0, 100.0)
                .on_step(|s: &mut Ui, steps, tx| s.set_volume(s.config.volume + f64::from(steps) * 5.0, tx))
                .on_set_value(|s: &mut Ui, to, tx| s.set_volume(to, tx))
                .on_drag(|s: &mut Ui, d: &mut Drag, tx| {
                    s.set_volume(f64::from((d.x / d.w).clamp(0.0, 1.0)) * 100.0, tx);
                    tx.instant();
                }),
        )
}

fn menu_button(key: &str, glyph: &'static Icon, label: &str, which: Menu) -> El {
    control(key, glyph, label, 46.0).on_press(move |s: &mut Ui, tx: &mut Tx| {
        if let Some(w) = &mut s.watching {
            w.menu = if w.menu == Some(which) { None } else { Some(which) };
        }
        s.show_controls(tx);
        // `show_controls` thinks nothing visible changed while the controls are already up.
        tx.focus_when_shown("menu-chosen", tx.focus_visible());
    })
}

/// A line to move a time by small steps.
fn stepper(key: &str, name: &str, seconds: f64, step: fn(&mut Ui, f64)) -> El {
    let time = format::offset(seconds);
    let press = |side: &str, face: &str, label: String, by: f64| {
        row()
            .key(format!("{key}-{side}"))
            .role("button")
            .label(label)
            .size(34.0, 34.0)
            .center()
            .radius(17.0)
            .fill(white(0.1))
            .hover(white(0.12))
            .focusable(true)
            .focus_ring(2.5, 0.0, white(0.95))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui| step(s, by))
            .child(text(face.to_owned()).font(font::BUTTON).color(white(1.0)))
    };
    row()
        .key(key.to_owned())
        .role("group")
        .label(format!("{name}, {time}"))
        .h(48.0)
        .px(14.0)
        .mt(6.0)
        .gap(8.0)
        .items_center()
        .child(text(name.to_owned()).font(font::META).color(white(0.72)).grow(1.0))
        .child(press("less", "−", trf!("{name}: earlier", name = name), -1.0))
        .child(row().w(58.0).justify_center().child(text(time).font(font::TIME).color(white(1.0))))
        .child(press("more", "+", trf!("{name}: later", name = name), 1.0))
}

pub(super) fn line(key: String, label: String, on: bool) -> El {
    row()
        .key(if on { "menu-chosen".to_owned() } else { key })
        .role("menuitemradio")
        .checked(on)
        .label(label.clone())
        .h(44.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .hover(white(0.1))
        .focusable(true)
        .focus_ring(2.5, -2.0, white(0.95))
        .cursor(Cursor::Pointer)
        .child(if on { icon(&CHECK, 18.0).color(white(1.0)) } else { el().size(18.0, 18.0) })
        .child(text(label).font(font::CARD).color(white(if on { 1.0 } else { 0.82 })).truncate())
}

/// How far along the queue is, and what order it goes in.
pub(super) fn queue_head(q: &Queue) -> El {
    let (glyph, repeat) = match q.repeat {
        Repeat::Off => (&REPEAT, tr("Repeat: off")),
        Repeat::All => (&REPEAT, tr("Repeat: all")),
        Repeat::One => (&REPEAT_ONE, tr("Repeat: this one")),
    };
    let lit = |button: El, on: bool| if on { button.fill(white(0.24)) } else { button };
    row()
        .h(50.0)
        .pl(14.0)
        .pr(4.0)
        .gap(6.0)
        .items_center()
        .child(
            text(trf!("{n} of {all}", n = q.at + 1, all = q.items.len())).font(font::META).color(white(0.72)).grow(1.0),
        )
        .child(
            lit(control("queue-shuffle", &SHUFFLE, tr("Shuffle"), 40.0), q.is_shuffled()).on_press(Ui::toggle_shuffle),
        )
        .child(lit(control("queue-repeat", glyph, repeat, 40.0), q.repeat != Repeat::Off).on_press(Ui::cycle_repeat))
}

/// The queue around the present one: nobody scrolls through a thousand here.
pub(super) fn queue_lines(q: &Queue) -> Vec<El> {
    let from = q.at.saturating_sub(20);
    let around = q.items.iter().enumerate().skip(from).take(120).map(|(n, item)| {
        let name = match (format::episode_number(item).filter(|_| item.kind == ItemKind::Episode), item.kind) {
            (Some(number), _) => format!("{}  {number}", format::title(item)),
            (None, ItemKind::Audio) => format!("{}  ·  {}", item.name, format::artists(item)),
            _ => item.name.clone(),
        };
        let now = n == q.at;
        let pick =
            line(format!("queue-{n}"), name, now).grow(1.0).min_w(0.0).on_press(move |s: &mut Ui, tx: &mut Tx| {
                if s.queue.as_ref().is_some_and(|q| q.at != n) {
                    s.jump_to(n, false, tx);
                }
            });
        let out = control(&format!("queue-out-{n}"), &CLOSE, tr("Take out of the queue"), 38.0);
        row().h(44.0).items_center().child(pick).children((!now).then(|| {
            out.on_press(move |s: &mut Ui| {
                s.take_out(n);
            })
        }))
    });
    around.collect()
}

fn channel_lines(s: &Ui, q: &Queue) -> Vec<El> {
    let around = q.items.iter().enumerate().skip(q.at.saturating_sub(20)).take(120);
    let lines = around.map(|(n, item)| {
        let on = live::title_now(s, &item.id).map(|t| format!("  ·  {t}")).unwrap_or_default();
        line(format!("queue-{n}"), format!("{}{on}", item.name), n == q.at)
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.jump_to(n, true, tx))
    });
    lines.collect()
}

fn menu(s: &Ui, w: &Watching, which: Menu, room: Room) -> El {
    let tracks = |kind: TrackKind| {
        w.choices(kind).into_iter().map(move |c| {
            let key = match c.pick {
                Pick::Server(stream) => format!("stream-{stream}"),
                Pick::Player(track) => format!("track-{track}"),
                Pick::None => "track-off".into(),
            };
            line(key, c.label, c.selected).on_press(move |s: &mut Ui| s.pick(kind, c.pick))
        })
    };
    let lines: Vec<El> = match which {
        Menu::Audio => {
            let delay =
                stepper("audio-delay", tr("Sound delay"), s.config.audio_delay, |s, by| s.delay_audio(by * 0.05));
            tracks(TrackKind::Audio).chain([delay]).collect()
        }
        Menu::Subtitles => {
            let none = !w.choices(TrackKind::Subtitle).iter().any(|c| c.selected);
            let off = line("track-off".into(), tr("Off").into(), none)
                .on_press(|s: &mut Ui| s.pick(TrackKind::Subtitle, Pick::None));
            let delay = stepper("subtitle-delay", tr("Timing"), w.subtitle_delay, |s, by| s.delay_subtitles(by * 0.1));
            // Drawn into the picture, they can't be moved.
            let own = w.choices(TrackKind::Subtitle).iter().any(|c| c.selected && matches!(c.pick, Pick::Player(_)));
            std::iter::once(off).chain(tracks(TrackKind::Subtitle)).chain(own.then_some(delay)).collect()
        }
        Menu::Chapters => {
            let all = w.chapters();
            let now = all.iter().rposition(|c| c.0 <= w.status.time + 0.5);
            let each = all.into_iter().enumerate().map(|(n, (at, name))| {
                let label = format!("{}  {name}", format::clock(at));
                line(format!("chapter-{n}"), label, Some(n) == now).on_press(move |s: &mut Ui| {
                    s.seek(at, true);
                    s.close_menu();
                })
            });
            each.collect()
        }
        Menu::Queue => match &s.queue {
            // Channels have an order of their own, and none is ever through.
            Some(q) if w.live => channel_lines(s, q),
            Some(q) => std::iter::once(queue_head(q)).chain(queue_lines(q)).collect(),
            None => return el(),
        },
        Menu::More => more::lines(s, w),
        Menu::Speed => SPEEDS
            .iter()
            .map(|&speed| {
                let name = if speed == 1.0 { tr("Normal").into() } else { format!("{speed}×") };
                line(format!("speed-{speed}"), name, (w.status.speed - speed).abs() < 0.01).on_press(
                    move |s: &mut Ui| {
                        s.video.with(|p| p.set_speed(speed));
                        s.close_menu();
                    },
                )
            })
            .collect(),
    };
    col()
        .key("player-menu")
        .role("menu")
        .pin(None, None, Some(room.gutter), Some(88.0))
        .w(if matches!(which, Menu::Queue | Menu::More) { 400.0_f32 } else { 280.0 }.min(room.w - room.gutter * 2.0))
        .max_h((room.h - 160.0).max(120.0))
        .padding(8.0)
        .radius(16.0)
        .fill(Color::srgb(0x1B1D20).alpha(0.97))
        .border(1.0, white(0.12))
        .shadow(8.0, 32.0, Color::srgb(0).alpha(0.5))
        .transition(Transition::opacity().combined(Transition::offset(0.0, 8.0)))
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .children(lines)
}

fn failure(room: Room, why: &str) -> El {
    col().pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h).center().child(
        col()
            .w((room.w - 48.0).min(460.0))
            .gap(12.0)
            .child(text(tr("This can't be played")).font(font::PAGE).color(white(1.0)).wrap())
            .child(text(why.to_owned()).font(font::BODY).color(white(0.78)).max_w(460.0).wrap())
            .child(row().gap(10.0).mt(8.0).child(
                pill("retry", &RESTART, tr("Try again").into()).on_press(|s: &mut Ui, tx: &mut Tx| s.retry(tx)),
            )),
    )
}
