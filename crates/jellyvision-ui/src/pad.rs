//! Game controllers: what each button does, which depends on what is in front.

use crate::state::{Page, Stage, Ui};
use crate::typing::Field;
use rune::{Key, Tx};

/// The parts of a controller, named by where they sit: makers don't agree on the letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    /// The cross, or the left stick.
    Up,
    Down,
    Left,
    Right,
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    Start,
    Select,
    LeftStick,
    RightStick,
    /// The right stick.
    LookUp,
    LookDown,
    LookLeft,
    LookRight,
}

pub(crate) fn send(tx: &mut Tx, key: Key) {
    tx.send_key(key.into());
}

fn letter(what: &str) -> Key {
    Key::Text(what.into())
}

impl Ui {
    /// Something on a controller went down, or `again` is still held. Every program hears a
    /// controller, not only the one in front.
    pub fn on_pad(&mut self, pad: Pad, again: bool, tx: &mut Tx) {
        if !self.in_front.get() {
            return;
        }
        if self.typing.is_some() {
            return self.type_with(pad, again, tx);
        }
        match pad {
            Pad::Up => return send(tx, Key::Up),
            Pad::Down => return send(tx, Key::Down),
            Pad::Left => return send(tx, Key::Left),
            Pad::Right => return send(tx, Key::Right),
            _ => {}
        }
        let playing = self.player_in_front() && !self.has_dialog();
        let looks = matches!(pad, Pad::LookUp | Pad::LookDown | Pad::LookLeft | Pad::LookRight);
        let winds = matches!(pad, Pad::LeftTrigger | Pad::RightTrigger);
        let shoulders = matches!(pad, Pad::LeftShoulder | Pad::RightShoulder);
        let over = !self.player_in_front() && !self.has_dialog();
        let (leafing, reading) = (over && self.leafing.is_some(), over && self.reading.is_some());
        if again && !(looks || winds && (playing || leafing) || shoulders && leafing) {
            return;
        }
        if leafing && self.on_leaf_pad(pad, tx) || reading && self.on_book_pad(pad, tx) {
            return;
        }
        match pad {
            Pad::South => match tx.focused().and_then(Field::of).filter(|_| tx.text_focused()) {
                Some(field) => self.type_into(field, tx),
                None => send(tx, Key::Enter),
            },
            // In a field, Escape would only leave the field.
            Pad::East if tx.text_focused() && !self.has_dialog() && self.can_go_back() => {
                self.back(tx);
            }
            Pad::East => send(tx, Key::Escape),
            Pad::Select => tx.toggle_full_screen(),
            Pad::RightStick => self.toggle_help(tx),
            Pad::LeftStick if self.watching.is_some() => self.toggle_mute(tx),
            Pad::Start if self.watching.is_some() => self.toggle_pause(tx),
            Pad::LeftTrigger if self.watching.is_some() => self.skip(-10.0, tx),
            Pad::RightTrigger if self.watching.is_some() => self.skip(30.0, tx),
            _ if playing => match pad {
                Pad::West => send(tx, letter("s")),
                Pad::North => send(tx, letter("a")),
                Pad::LeftShoulder => send(tx, Key::PageUp),
                Pad::RightShoulder => send(tx, Key::PageDown),
                Pad::LookUp => self.set_volume(self.config.volume + 5.0, tx),
                Pad::LookDown => self.set_volume(self.config.volume - 5.0, tx),
                Pad::LookLeft => self.skip(-10.0, tx),
                Pad::LookRight => self.skip(10.0, tx),
                _ => {}
            },
            // Moves the focus rather than the page, or the next press would jump back.
            Pad::LookUp => (0..3).for_each(|_| send(tx, Key::Up)),
            Pad::LookDown => (0..3).for_each(|_| send(tx, Key::Down)),
            Pad::LookLeft => (0..3).for_each(|_| send(tx, Key::Left)),
            Pad::LookRight => (0..3).for_each(|_| send(tx, Key::Right)),
            _ if self.has_dialog() || self.stage != Stage::Browsing => {}
            Pad::West => send(tx, Key::ContextMenu),
            Pad::North => {
                self.go(Page::Search, tx);
                self.type_into(Field::Search, tx);
            }
            Pad::LeftShoulder => self.next_place(false, tx),
            Pad::RightShoulder => self.next_place(true, tx),
            _ => {}
        }
    }

    /// From one place in the rail to the one beside it.
    fn next_place(&mut self, on: bool, tx: &mut Tx) {
        let places = crate::pages::places(self);
        // A page further in belongs to the place it was opened from.
        let here = places.iter().position(|p| self.is_under(&p.0)).unwrap_or(0);
        let to = if on { here + 1 } else { here + places.len() - 1 } % places.len();
        let page = places[to].0.clone();
        let key = format!("rail-{}", page.key());
        self.go(page, tx);
        tx.focus_when_shown(key, true);
    }
}
