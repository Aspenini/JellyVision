//! What every key, button and part of the mouse does.

use crate::icons::CLOSE;
use crate::parts::{Room, round};
use crate::state::Ui;
use crate::theme::font;
use rune::{Color, El, ScrollSpec, Transition, Tx, col, el, row, text};

type Lines = &'static [(&'static str, &'static str)];

const KEYBOARD: Lines = &[
    ("Move, open, back", "Arrows, Enter, Esc"),
    ("Back, forward", "Alt + Left, Alt + Right"),
    ("Menu of a title", "Menu key or Shift + F10"),
    ("Search", "/ or Ctrl + F"),
    ("Settings", "Ctrl + ,"),
    ("Refresh", "F5"),
    ("Full screen", "F11"),
    ("This list", "F1 or ?"),
];

const KEYBOARD_PLAYER: Lines = &[
    ("Play or pause", "Space or K"),
    ("Back or on 10 seconds", "J, L or Left, Right"),
    ("To the start, to a tenth", "Home, 0 to 9"),
    ("Chapter; with live TV, channel", "Page Up, Page Down"),
    ("Skip the intro, next, previous", "I, N, P"),
    ("Volume, mute", "+, −, M"),
    ("Next sound track, next subtitles", "A, S"),
    ("Subtitles earlier, later", "G, H"),
    ("Slower, faster", "<, >"),
    ("Queue, watch together", "Q, T"),
    ("Full screen", "F"),
];

const PAD: Lines = &[
    ("Move, open, back", "D-pad or left stick, A, B"),
    ("Menu of a title", "X"),
    ("Search", "Y"),
    ("Place before, after", "LB, RB"),
    ("Move faster", "Right stick"),
    ("Type into a field", "A"),
    ("Full screen", "View"),
    ("This list", "Press the right stick"),
];

const PAD_PLAYER: Lines = &[
    ("Play or pause", "Menu"),
    ("Back 10, on 30 seconds", "LT, RT"),
    ("Chapter; with live TV, channel", "LB, RB"),
    ("Volume", "Right stick up, down"),
    ("Back or on 10 seconds", "Right stick left, right"),
    ("Mute", "Press the left stick"),
    ("Next subtitles, next sound track", "X, Y"),
    ("Everything else", "D-pad down, then pick"),
];

const MOUSE: Lines = &[
    ("Menu of a title", "Right button"),
    ("Back, forward", "Side buttons"),
    ("Along a row", "Shift + wheel, or its arrows"),
    ("Volume, over a video", "Wheel"),
    ("Play or pause", "Click the picture"),
    ("Full screen", "Double-click the picture"),
    ("Type into a field", "The button beside it"),
];

impl Ui {
    pub(crate) fn toggle_help(&mut self, tx: &mut Tx) {
        self.helping = !self.helping;
        if self.helping {
            tx.focus_when_shown("help-close", tx.focus_visible());
        }
    }
}

pub(crate) fn dialog(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(860.0);
    let inner = w - 48.0;
    let columns = if inner > 640.0 { 2.0 } else { 1.0 };
    let each = (inner - 32.0 * (columns - 1.0)) / columns;
    let part = |title: &str, lines: Lines| {
        col()
            .key(format!("help-{title}"))
            .role("group")
            .label(title.to_owned())
            .w(each)
            .gap(7.0)
            .pb(18.0)
            .child(text(title.to_owned()).font(font::HEADING).color(t.text).mb(2.0))
            .children(lines.iter().map(|(what, how)| {
                row()
                    .w(each)
                    .gap(12.0)
                    .justify_between()
                    .child(text(*what).font(font::META).color(t.soft).max_w(each * 0.52).wrap())
                    .child(text(*how).font(font::META).color(t.text).max_w(each * 0.46).wrap().align(rune::Align::End))
            }))
    };
    let side = |parts: Vec<El>| col().w(each).children(parts);
    let keyboard = vec![part("Keyboard", KEYBOARD), part("Keyboard, in the player", KEYBOARD_PLAYER)];
    let rest = vec![part("Controller", PAD), part("Controller, in the player", PAD_PLAYER), part("Mouse", MOUSE)];
    let lists = row().gap(32.0).flex_wrap().child(side(keyboard)).child(side(rest));
    let dialog = col()
        .key("help")
        .role("dialog")
        .label("Keys and buttons")
        .w(w)
        .padding(24.0)
        .gap(16.0)
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.helping = false)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .on_key(|_: &mut Ui, e, tx| {
            // There is nothing to move to in here, so the arrows move the list.
            let by = match e.key {
                rune::Key::Down | rune::Key::PageDown => 1,
                rune::Key::Up | rune::Key::PageUp => -1,
                _ => return false,
            };
            tx.scroll_page("help-list", by);
            true
        })
        .child(
            row()
                .w(inner)
                .justify_between()
                .items_center()
                .child(text("Keys and buttons").font(font::HEADING).color(t.text))
                .child(
                    round(s, "help-close", &CLOSE, "Close", false)
                        .size(38.0, 38.0)
                        .on_press(|s: &mut Ui| s.helping = false),
                ),
        )
        .child(
            col()
                .key("help-list")
                .w(inner)
                .max_h((room.h - 150.0).max(160.0))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(lists),
        );
    el().key("help-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0).alpha(0.55))
        .transition(Transition::opacity())
        .center()
        .child(dialog)
}
