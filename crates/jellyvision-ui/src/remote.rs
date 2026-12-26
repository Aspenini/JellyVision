//! Other devices: doing what they ask for here, and telling them what to do.

use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{Room, button, round};
use crate::queue::{Queue, Repeat};
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::api::{self, Ask, Button, Order, PlayHow, Repeating, Session};
use jellyvision_core::{Command, Item, Steer};
use jellyvision_player::TrackKind;
use rune::{Color, El, Key, KeyEvent, ScrollSpec, Transition, Tx, col, el, icon, row, text};
use std::time::Duration;

/// Seconds between two looks at what the others are doing, while somebody is looking.
const LOOK: f64 = 2.0;

/// The open "Play on another device" dialog.
pub(crate) struct Casting {
    /// What to play there, if the dialog was opened for something.
    item: Option<Item>,
    /// `None` until the server has said.
    pub devices: Option<Vec<Session>>,
    look: f64,
}

impl Ui {
    // ---- Doing as told ----

    pub(crate) fn play_these(&mut self, items: Vec<Item>, at: usize, start: f64, how: PlayHow, tx: &mut Tx) {
        let mut items: Vec<_> = items.into_iter().filter(|i| i.kind.is_playable()).collect();
        if items.is_empty() {
            return self.say(tr("Another device asked for something that can't be played here.").into());
        }
        if how == PlayHow::Now || self.watching.is_none() {
            let at = at.min(items.len() - 1);
            let first = items[at].clone();
            if self.share(&items, at, start) {
                return;
            }
            if items.len() == 1 {
                // On its own, an episode is still followed by the next.
                self.play(&first, true, tx);
            } else {
                self.play_all(std::mem::take(&mut items), at, false, tx);
            }
            if let Some(w) = &mut self.watching {
                w.start_at = Some(start);
            }
            return;
        }
        let shared = self.is_shared();
        let present = self.watching.as_ref().map(|w| w.shown().clone());
        let queue = self.queue.get_or_insert_with(|| Queue::new(present.into_iter().collect(), 0));
        let to = if how == PlayHow::Next { queue.at + 1 } else { queue.items.len() };
        let to = to.min(queue.items.len());
        self.say(match items.len() {
            1 => trf!("{name} was added to the queue", name = items[0].name),
            n => trf!("{n} titles were added to the queue", n = n),
        });
        if shared {
            let items = items.into_iter().map(|i| i.id).collect();
            self.ask(Ask::Add { items, next: how == PlayHow::Next });
        } else if let Some(queue) = &mut self.queue {
            queue.items.splice(to..to, items);
        }
    }

    pub(crate) fn obey(&mut self, order: Order, tx: &mut Tx) {
        let watching = self.watching.is_some();
        match order {
            Order::Pause if watching => self.set_paused(true, tx),
            Order::Unpause if watching => self.set_paused(false, tx),
            Order::PlayPause if watching => self.toggle_pause(tx),
            Order::Stop => self.stop_watching(tx),
            Order::Next | Order::ChannelUp => self.play_next(tx),
            Order::Previous | Order::ChannelDown => self.play_previous(tx),
            Order::Seek(to) => {
                self.seek(to, true);
                self.show_controls(tx);
            }
            Order::Forward if watching => self.skip(30.0, tx),
            Order::Rewind if watching => self.skip(-10.0, tx),
            Order::Press(what) => {
                let key = match what {
                    Button::Up => Key::Up,
                    Button::Down => Key::Down,
                    Button::Left => Key::Left,
                    Button::Right => Key::Right,
                    Button::PageUp => Key::PageUp,
                    Button::PageDown => Key::PageDown,
                    Button::Select => Key::Enter,
                    Button::Back => Key::Escape,
                };
                tx.send_key(KeyEvent { key, mods: Default::default() });
            }
            // Only into a field: elsewhere letters are shortcuts, and a title would set off many.
            Order::Type(what) if tx.text_focused() => {
                for c in what.chars().filter(|c| !c.is_control()) {
                    tx.send_key(KeyEvent { key: Key::Text(c.to_string()), mods: Default::default() });
                }
            }
            Order::Volume(percent) => self.set_volume(percent, tx),
            Order::Louder => self.set_volume(self.config.volume + 5.0, tx),
            Order::Quieter => self.set_volume(self.config.volume - 5.0, tx),
            Order::Mute(how) => {
                let muted = self.watching.as_ref().is_some_and(|w| w.status.muted);
                if how != Some(muted) {
                    self.toggle_mute(tx);
                }
            }
            Order::Audio(stream) => self.pick_stream(TrackKind::Audio, Some(stream)),
            Order::Subtitle(stream) => self.pick_stream(TrackKind::Subtitle, stream),
            Order::Repeat(how) => {
                self.set_repeat(match how {
                    Repeating::None => Repeat::Off,
                    Repeating::All => Repeat::All,
                    Repeating::One => Repeat::One,
                });
            }
            Order::Shuffle(on) => {
                if self.queue.as_ref().is_some_and(|q| q.is_shuffled() != on) {
                    self.toggle_shuffle();
                }
            }
            Order::FullScreen => tx.toggle_full_screen(),
            Order::Controls if watching => self.show_controls(tx),
            Order::Say { title, text } => {
                self.say(if title.is_empty() { text } else { format!("{title}: {text}") });
            }
            // A page can't be seen behind a film, and nobody means to stop that this way.
            _ if self.player_in_front() => {}
            Order::Show(id) => self.open(Page::Detail(id), tx),
            Order::Home => self.go(Page::Home, tx),
            Order::Search => self.go(Page::Search, tx),
            Order::Settings => self.go(Page::Settings, tx),
            Order::Guide if self.has_live() => self.go(Page::Live, tx),
            _ => {}
        }
    }

    fn has_live(&self) -> bool {
        self.libraries.iter().any(|l| l.collection_type.as_deref() == Some("livetv"))
    }

    // ---- Telling others ----

    pub(crate) fn cast(&mut self, item: Option<Item>, tx: &mut Tx) {
        self.casting = Some(Casting { item, devices: None, look: 0.0 });
        tx.focus_when_shown("cast-close", false);
    }

    pub(crate) fn follow_casting(&mut self, tx: &mut Tx) {
        let Some(c) = &mut self.casting else { return };
        if self.clock >= c.look {
            c.look = self.clock + LOOK;
            self.engine.send(Command::Devices);
        }
        tx.wake_after(Duration::from_secs_f64((c.look - self.clock).max(0.1)));
    }

    fn steer(&mut self, session: &str, what: Steer) {
        self.engine.send(Command::Steer { session: session.to_owned(), what });
        if let Some(c) = &mut self.casting {
            // A moment for it to happen there.
            c.look = self.clock + 0.4;
        }
    }
}

pub(crate) fn dialog(s: &Ui, room: Room, c: &Casting) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(560.0);
    let inner = w - 48.0;
    let known = match c.devices.as_deref() {
        None => col().child(text(tr("Looking for other devices.")).font(font::BODY).color(t.soft)),
        Some([]) => {
            let why = tr("None is there right now. A television or phone shows up here while Jellyfin is open on it, \
                       signed in to the same server.");
            col().child(text(why).font(font::BODY).color(t.soft).max_w(inner).wrap())
        }
        Some(all) => col()
            .key("cast-list")
            .max_h((room.h - 260.0).max(160.0))
            .gap(12.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .children(all.iter().map(|d| device(s, d, c.item.as_ref(), inner))),
    };
    let dialog = col()
        .key("cast")
        .role("dialog")
        .label(tr("Other devices"))
        .w(w)
        .padding(24.0)
        .gap(16.0)
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.casting = None)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .child(
            row()
                .w(inner)
                .justify_between()
                .items_center()
                .child(text(tr("Other devices")).font(font::HEADING).color(t.text))
                .child(
                    round(s, "cast-close", &CLOSE, tr("Close"), false)
                        .size(38.0, 38.0)
                        .on_press(|s: &mut Ui| s.casting = None),
                ),
        )
        .children(c.item.as_ref().map(|i| {
            text(trf!("Play {name} on", name = i.name)).font(font::BODY).color(t.soft).max_w(inner).truncate()
        }))
        .child(known);
    el().key("cast-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0).alpha(0.55))
        .transition(Transition::opacity())
        .center()
        .child(dialog)
}

fn device(s: &Ui, d: &Session, item: Option<&Item>, w: f32) -> El {
    let t = &s.theme;
    let id = d.id.clone();
    let who = [d.client.clone(), d.user_name.clone()].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    let mut head = row().w(w - 32.0).gap(14.0).items_center().child(icon(&CAST, 24.0).color(t.soft)).child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(text(d.device_name.clone()).font(font::CARD).color(t.text).truncate())
            .child(text(who).font(font::META).color(t.faint).truncate()),
    );
    if let Some(item) = item {
        let (id, item) = (id.clone(), item.clone());
        head = head.child(button(s, &format!("cast-play-{id}"), Some(&PLAY), tr("Play"), true).on_press(
            move |s: &mut Ui| {
                let from = api::ticks_to_seconds(item.user_data.playback_position_ticks);
                s.steer(&id, Steer::Play(item.id.clone(), from));
            },
        ));
    }
    let mut out = col().w(w).padding(16.0).gap(12.0).radius(14.0).fill(t.text.alpha(0.05)).child(head);
    if let Some(playing) = &d.now_playing_item {
        let paused = d.play_state.is_paused;
        let time = d.play_state.position_ticks.map(|t| format::clock(api::ticks_to_seconds(t)));
        let length = playing.runtime_seconds().map(format::clock);
        let times = [time, length].into_iter().flatten().collect::<Vec<_>>().join("  /  ");
        let name = match format::title(playing) {
            series if series != playing.name => format!("{series}  ·  {}", playing.name),
            name => name.to_owned(),
        };
        let act = |key: &str, glyph, label: &str, what: Steer| {
            let id = id.clone();
            round(s, &format!("{key}-{id}"), glyph, label, false)
                .size(40.0, 40.0)
                .on_press(move |s: &mut Ui| s.steer(&id, what.clone()))
        };
        let volume = d.play_state.volume_level;
        let louder = |by: i32| volume.map(|v| Steer::Volume((v + by).clamp(0, 100)));
        out = out
            .child(
                row()
                    .w(w - 32.0)
                    .gap(12.0)
                    .items_center()
                    .child(text(name).font(font::META).color(t.text).truncate().grow(1.0).min_w(0.0))
                    .child(text(times).font(font::TIME).color(t.soft)),
            )
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(act("cast-previous", &PREVIOUS, tr("Previous"), Steer::Previous))
                    .child(act(
                        "cast-toggle",
                        if paused { &PLAY } else { &PAUSE },
                        if paused { tr("Play") } else { tr("Pause") },
                        Steer::PlayPause,
                    ))
                    .child(act("cast-next", &NEXT, tr("Next"), Steer::Next))
                    .child(act("cast-stop", &CLOSE, tr("Stop"), Steer::Stop))
                    .children(louder(-10).map(|v| act("cast-quieter", &MUTED, tr("Quieter"), v).ml(16.0)))
                    .children(volume.map(|v| text(format!("{v} %")).font(font::TIME).color(t.soft)))
                    .children(louder(10).map(|v| act("cast-louder", &VOLUME, tr("Louder"), v))),
            );
    }
    out
}
