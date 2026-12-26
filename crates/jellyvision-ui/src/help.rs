//! What every key, button and part of the mouse does.

use crate::icons::CLOSE;
use crate::lang::{later, tr};
use crate::parts::{Room, round};
use crate::state::Ui;
use crate::theme::font;
use rune::{Color, El, ScrollSpec, Transition, Tx, col, el, row, text};

type Lines = &'static [(&'static str, &'static str)];

const KEYBOARD_LEAVES: Lines = &[
    (later("Next, previous"), later("Right, Left or Page Down, Page Up")),
    (later("First, last"), later("Home, End")),
    (later("Slideshow"), later("Space")),
    (later("Larger, smaller, all of it"), "+, −, 0"),
    (later("As wide as the window"), "W"),
    (later("Move an enlarged picture"), later("Arrows")),
    (later("To a tenth of a book"), later("1 to 9")),
    (later("About this photo, favourite"), "D, H"),
    (later("The buttons"), later("Enter")),
    (later("Full screen, close"), later("F, Esc")),
];

const PAD_LEAVES: Lines = &[
    (later("Next, previous"), later("D-pad or RB, LB")),
    (later("Larger, smaller"), later("RT, LT")),
    (later("Move an enlarged picture"), later("Right stick")),
    (later("Slideshow"), later("Menu")),
    (later("Favourite"), "X"),
    (later("About a photo; a page as wide as the window"), "Y"),
    (later("The buttons, close"), "A, B"),
];

const MOUSE_LEAVES: Lines = &[
    (later("Next, previous"), later("Pull the picture aside; in books, click a side")),
    (later("Larger, smaller"), later("Wheel; in books, Ctrl + wheel")),
    (later("Move an enlarged picture"), later("Pull it")),
];

const KEYBOARD_BOOK: Lines = &[
    (later("A page on, a page back"), later("Right, Left or Space")),
    (later("A few lines"), later("Down, Up")),
    (later("Next, previous chapter"), "N, P"),
    (later("Start, end of the chapter"), later("Home, End")),
    (later("To a tenth of the book"), later("1 to 9")),
    (later("Contents"), "C"),
    (later("Larger, smaller text"), "+, −"),
    (later("Full screen, close"), later("F, Esc")),
];

const PAD_BOOK: Lines = &[
    (later("A page on, a page back"), later("D-pad right, left")),
    (later("Scroll"), later("Right stick")),
    (later("Next, previous chapter"), later("RB, LB")),
    (later("Larger, smaller text"), later("RT, LT")),
    (later("Contents, close"), "Y, B"),
];

const KEYBOARD: Lines = &[
    (later("Move, open, back"), later("Arrows, Enter, Esc")),
    (later("Back, forward"), later("Alt + Left, Alt + Right")),
    (later("Menu of a title"), later("Menu key or Shift + F10")),
    (later("Search"), later("/ or Ctrl + F")),
    (later("Settings"), later("Ctrl + ,")),
    (later("Letter in a library"), later("The letter")),
    (later("Refresh"), "F5"),
    (later("Full screen"), "F11"),
    (later("This list"), later("F1 or ?")),
];

const KEYBOARD_PLAYER: Lines = &[
    (later("Play or pause"), later("Space or K")),
    (later("Back or on 10 seconds"), later("J, L or Left, Right")),
    (later("To the start, to a tenth"), later("Home, 0 to 9")),
    (later("Chapter; with live TV, channel"), later("Page Up, Page Down")),
    (later("Skip the intro, next, previous"), "I, N, P"),
    (later("Volume, mute"), "+, −, M"),
    (later("Next sound track, next subtitles"), "A, S"),
    (later("Subtitles earlier, later"), "G, H"),
    (later("Slower, faster"), "<, >"),
    (later("Queue, watch together"), "Q, T"),
    (later("Picture shape, playback details"), "Z, D"),
    (later("Full screen"), "F"),
];

const PAD: Lines = &[
    (later("Move, open, back"), later("D-pad or left stick, A, B")),
    (later("Menu of a title"), "X"),
    (later("Search"), "Y"),
    (later("Place before, after"), later("LB, RB")),
    (later("Move faster"), later("Right stick")),
    (later("Type into a field"), "A"),
    (later("Full screen"), later("View")),
    (later("This list"), later("Press the right stick")),
];

const PAD_PLAYER: Lines = &[
    (later("Play or pause"), later("Menu")),
    (later("Back 10, on 30 seconds"), later("LT, RT")),
    (later("Chapter; with live TV, channel"), later("LB, RB")),
    (later("Volume"), later("Right stick up, down")),
    (later("Back or on 10 seconds"), later("Right stick left, right")),
    (later("Mute"), later("Press the left stick")),
    (later("Next subtitles, next sound track"), "X, Y"),
    (later("Everything else"), later("D-pad down, then pick")),
];

const MOUSE: Lines = &[
    (later("Menu of a title"), later("Right button")),
    (later("Back, forward"), later("Side buttons")),
    (later("Along a row"), later("Shift + wheel, or its arrows")),
    (later("Volume, over a video"), later("Wheel")),
    (later("Play or pause"), later("Click the picture")),
    (later("Full screen"), later("Double-click the picture")),
    (later("Type into a field"), later("The button beside it")),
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
                    .child(text(tr(what)).font(font::META).color(t.soft).max_w(each * 0.52).wrap())
                    .child(
                        text(tr(how)).font(font::META).color(t.text).max_w(each * 0.46).wrap().align(rune::Align::End),
                    )
            }))
    };
    let side = |parts: Vec<El>| col().w(each).children(parts);
    let (keyboard, rest) = if s.leafing.is_some() {
        (
            vec![part(tr("Keyboard"), KEYBOARD_LEAVES)],
            vec![part(tr("Controller"), PAD_LEAVES), part(tr("Mouse"), MOUSE_LEAVES)],
        )
    } else if s.reading.is_some() {
        (vec![part(tr("Keyboard"), KEYBOARD_BOOK)], vec![part(tr("Controller"), PAD_BOOK)])
    } else {
        (
            vec![part(tr("Keyboard"), KEYBOARD), part(tr("Keyboard, in the player"), KEYBOARD_PLAYER)],
            vec![
                part(tr("Controller"), PAD),
                part(tr("Controller, in the player"), PAD_PLAYER),
                part(tr("Mouse"), MOUSE),
            ],
        )
    };
    let lists = row().gap(32.0).flex_wrap().child(side(keyboard)).child(side(rest));
    let dialog = col()
        .key("help")
        .role("dialog")
        .label(tr("Keys and buttons"))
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
                .child(text(tr("Keys and buttons")).font(font::HEADING).color(t.text))
                .child(
                    round(s, "help-close", &CLOSE, tr("Close"), false)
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
