//! A keyboard on screen, for a controller. Nothing else needs it: a phone or tablet brings its own.

use crate::icons::*;
use crate::lang::{tr, trf};
use crate::pad::{Pad, send};
use crate::parts::{Room, round};
use crate::state::Ui;
use crate::theme::font;
use rune::{Color, Cursor, El, Icon, Key, KeyEvent, TextEdit, Transition, Tx, col, el, icon, row, text};

/// The fields there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Search,
    Address,
    Name,
    Password,
    Playlist,
    /// The line of text a question asks for.
    Asked,
}

impl Field {
    pub fn of(key: &str) -> Option<Self> {
        [Self::Search, Self::Address, Self::Name, Self::Password, Self::Playlist, Self::Asked]
            .into_iter()
            .find(|f| f.key() == key)
    }

    fn key(self) -> &'static str {
        match self {
            Self::Search => "search-field",
            Self::Address => "sign-in-address",
            Self::Name => "sign-in-name",
            Self::Password => "sign-in-password",
            Self::Playlist => "add-to-name",
            Self::Asked => "asked",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Search => tr("Search"),
            Self::Address => tr("Server address"),
            Self::Name => tr("Name"),
            Self::Password => tr("Password"),
            Self::Playlist => tr("New playlist"),
            Self::Asked => tr("Answer"),
        }
    }

    /// What finishing it leads to.
    fn done(self) -> &'static str {
        match self {
            Self::Search => tr("Done"),
            Self::Address => tr("Connect"),
            Self::Name => tr("Next"),
            Self::Password => tr("Sign in"),
            Self::Playlist => tr("Create"),
            Self::Asked => tr("Done"),
        }
    }
}

/// Opens the keyboard on screen for whoever has only a mouse. Keys and controllers pass it by: the
/// first have a keyboard, and A on the field itself opens it for the second.
pub(crate) fn opener(s: &Ui, key: &str, field: Field) -> El {
    round(s, &format!("{key}-keys"), &KEYS, tr("Keyboard on screen"), false)
        .focusable(false)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.type_into(field, tx))
}

/// Up and down lead out of a field, which has only the one line. Without this, whoever has nothing
/// but arrows would be stuck in it.
pub(crate) fn ways_out(input: El, field: Field) -> El {
    input.on_key_preview(move |s: &mut Ui, e: &KeyEvent, tx| {
        if !e.mods.is_empty() {
            return false;
        }
        let page = match field {
            Field::Search => "page-search",
            Field::Playlist => "add-to",
            Field::Asked => "asking",
            _ => "sign-in-page",
        };
        let at_start = |s: &mut Ui| s.edited(field).is_some_and(|e| e.focus == 0 && e.anchor == 0);
        match e.key {
            Key::Down => tx.focus_next_in(page, true),
            // Above and beside this one there is only the rail.
            Key::Up if field == Field::Search => tx.focus("rail-page-search", true),
            Key::Left if field == Field::Search && at_start(s) => tx.focus("rail-page-search", true),
            Key::Up => tx.focus_previous_in(page, true),
            _ => return false,
        }
        true
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Set {
    #[default]
    Letters,
    Signs,
    Accents,
}

impl Set {
    fn rows(self) -> [&'static str; 4] {
        match self {
            // What an address needs is with the letters.
            Self::Letters => ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm.:/"],
            Self::Signs => ["!?@#$%&*()", "-_+=/\\|:;.", ",'\"`~^<>[]", "{}€£¥§°µ¿¡"],
            Self::Accents => ["àáâãäåæçèé", "êëìíîïñòóô", "õöøùúûüýÿß", "œšžčćđğłńş"],
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Letters => Self::Signs,
            Self::Signs => Self::Accents,
            Self::Accents => Self::Letters,
        }
    }
}

/// The open keyboard.
pub(crate) struct Typing {
    field: Field,
    set: Set,
    /// For one letter, as on a phone.
    capital: bool,
}

impl Typing {
    fn face(&self, c: char) -> String {
        let upper: String = c.to_uppercase().collect();
        // There is no single capital ß to type.
        if self.capital && upper.chars().count() == 1 { upper } else { c.into() }
    }
}

impl Ui {
    pub(crate) fn type_into(&mut self, field: Field, tx: &mut Tx) {
        self.typing = Some(Typing { field, set: Set::default(), capital: false });
        tx.focus_when_shown("type-1-0", true);
    }

    fn edited(&mut self, field: Field) -> Option<&mut TextEdit> {
        Some(match field {
            Field::Search => &mut self.query,
            Field::Address => &mut self.sign_in.address,
            Field::Name => &mut self.sign_in.name,
            Field::Password => &mut self.sign_in.password,
            Field::Playlist => return self.new_playlist(),
            Field::Asked => return self.asked(),
        })
    }

    /// A key as the field itself would take it.
    pub(crate) fn type_key(&mut self, key: Key) {
        let Some(t) = &mut self.typing else { return };
        let field = t.field;
        if matches!(key, Key::Text(_)) {
            t.capital = false;
        }
        if let Some(edit) = self.edited(field) {
            edit.key(&KeyEvent { key, mods: Default::default() }, None);
        }
        if field == Field::Search {
            self.search_changed();
        }
    }

    pub(crate) fn stop_typing(&mut self, tx: &mut Tx) {
        if let Some(t) = self.typing.take() {
            tx.focus_when_shown(t.field.key(), true);
        }
    }

    fn finish_typing(&mut self, tx: &mut Tx) {
        let Some(field) = self.typing.as_ref().map(|t| t.field) else { return };
        if field == Field::Name {
            return self.type_into(Field::Password, tx);
        }
        self.stop_typing(tx);
        match field {
            Field::Address => self.connect(),
            Field::Password => self.submit_password(),
            Field::Playlist => self.add_into_new(),
            Field::Asked => self.answer(tx),
            Field::Search | Field::Name => {}
        }
    }

    /// The controller, while the keyboard is open.
    pub(crate) fn type_with(&mut self, pad: Pad, again: bool, tx: &mut Tx) {
        match pad {
            Pad::Up | Pad::LookUp => send(tx, Key::Up),
            Pad::Down | Pad::LookDown => send(tx, Key::Down),
            Pad::Left | Pad::LookLeft => send(tx, Key::Left),
            Pad::Right | Pad::LookRight => send(tx, Key::Right),
            Pad::West => self.type_key(Key::Backspace),
            Pad::LeftShoulder => self.type_key(Key::Left),
            Pad::RightShoulder => self.type_key(Key::Right),
            _ if again => {}
            Pad::South => send(tx, Key::Enter),
            Pad::North => self.type_key(Key::Text(" ".into())),
            Pad::East => self.stop_typing(tx),
            Pad::Start => self.finish_typing(tx),
            Pad::LeftTrigger | Pad::LeftStick => self.toggle_capital(),
            Pad::RightTrigger => self.turn_keys(),
            Pad::Select | Pad::RightStick => {}
        }
    }

    fn toggle_capital(&mut self) {
        if let Some(t) = &mut self.typing {
            t.capital = !t.capital;
        }
    }

    fn turn_keys(&mut self) {
        if let Some(t) = &mut self.typing {
            t.set = t.set.next();
        }
    }
}

/// What is in the field so far, with the caret in it. The end near the caret, if it is long.
fn so_far(s: &Ui, field: Field) -> (String, String) {
    let edit = match field {
        Field::Search => &s.query,
        Field::Address => &s.sign_in.address,
        Field::Name => &s.sign_in.name,
        Field::Password => &s.sign_in.password,
        Field::Playlist => match s.adding.as_ref() {
            Some(a) => &a.name,
            None => return Default::default(),
        },
        Field::Asked => match s.office.question() {
            Some((edit, _)) => edit,
            None => return Default::default(),
        },
    };
    let (before, after) = edit.text.split_at_checked(edit.focus).unwrap_or((&edit.text, ""));
    let secret = match field {
        Field::Password => true,
        Field::Asked => s.office.question().is_some_and(|q| q.1),
        _ => false,
    };
    let shown = |part: &str| if secret { "•".repeat(part.chars().count()) } else { part.to_owned() };
    let (before, after) = (shown(before), shown(after));
    let long = before.chars().count().saturating_sub(36);
    let before = if long > 0 { format!("…{}", before.chars().skip(long).collect::<String>()) } else { before };
    (before, after.chars().take(20).collect())
}

pub(crate) fn view(s: &Ui, room: Room, typing: &Typing) -> El {
    const GAP: f32 = 6.0;
    let t = &s.theme;
    let w = (room.w - 24.0).min(760.0);
    let inner = w - 32.0;
    let one = (inner - GAP * 9.0) / 10.0;
    let high = ((room.h - 190.0) / 6.0).clamp(34.0, 50.0);
    let key = |key: String, label: String, w: f32, on: bool| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .size(w, high)
            .center()
            .radius(10.0)
            .fill(if on { t.accent } else { t.text.alpha(0.09) })
            .hover(t.text.alpha(0.1))
            .press_scale(0.95)
            .focusable(true)
            .focus_ring(3.0, 1.0, t.accent)
            .cursor(Cursor::Pointer)
    };
    let face =
        |label: &str, on: bool| text(label.to_owned()).font(font::HEADING).color(if on { t.on_accent } else { t.text });
    let picture = |glyph: &'static Icon| icon(glyph, 20.0).color(t.text);
    let letters = typing.set.rows().into_iter().enumerate().map(|(r, line)| {
        row().key(format!("type-row-{r}")).gap(GAP).children(line.chars().enumerate().map(|(n, c)| {
            let c = typing.face(c);
            // By place, so the focus stays where it is when the keys change.
            key(format!("type-{r}-{n}"), c.clone(), one, false)
                .child(face(&c, false))
                .on_press(move |s: &mut Ui| s.type_key(Key::Text(c.clone())))
        }))
    });
    let small = if one < 48.0 { font::META } else { font::BUTTON };
    let turned = match typing.set.next() {
        Set::Letters => "abc",
        Set::Signs => "#+=",
        Set::Accents => "äöü",
    };
    let wide = |n: f32| one * n + GAP * (n - 1.0);
    let last = row()
        .key("type-row-4")
        .gap(GAP)
        .child(
            key("type-capital".into(), tr("Capital letter").into(), one, typing.capital)
                .child(icon(&UP, 20.0).color(if typing.capital { t.on_accent } else { t.text }))
                .on_press(Ui::toggle_capital),
        )
        .child(
            key("type-turn".into(), trf!("More characters: {turned}", turned = turned), one, false)
                .child(text(turned).font(small).color(t.text))
                .on_press(Ui::turn_keys),
        )
        .child(
            key("type-space".into(), tr("Space").into(), wide(3.0), false)
                .child(text(tr("Space")).font(font::META).color(t.soft))
                .on_press(|s: &mut Ui| s.type_key(Key::Text(" ".into()))),
        )
        .child(
            key("type-left".into(), tr("Back one letter").into(), one, false)
                .child(picture(&LEFT))
                .on_press(|s: &mut Ui| s.type_key(Key::Left)),
        )
        .child(
            key("type-right".into(), tr("On one letter").into(), one, false)
                .child(picture(&RIGHT))
                .on_press(|s: &mut Ui| s.type_key(Key::Right)),
        )
        .child(
            key("type-erase".into(), tr("Delete").into(), one, false)
                .child(picture(&ERASE))
                .on_press(|s: &mut Ui| s.type_key(Key::Backspace)),
        )
        .child(
            key("type-done".into(), typing.field.done().into(), wide(2.0), true)
                .child(text(typing.field.done()).font(small).color(t.on_accent))
                .on_press(Ui::finish_typing),
        );
    let (before, after) = so_far(s, typing.field);
    let head = row()
        .w(inner)
        .h(44.0)
        .px(6.0)
        .gap(12.0)
        .items_center()
        .child(text(typing.field.label()).font(font::META).color(t.faint))
        .child(
            row()
                .key("type-so-far")
                .grow(1.0)
                .min_w(0.0)
                .items_center()
                .child(text(before).font(font::HEADING).color(t.text))
                .child(el().size(2.0, 22.0).mx(1.0).fill(t.accent).a11y_hidden())
                .child(text(after).font(font::HEADING).color(t.text).truncate()),
        );
    let hint = tr("X deletes  ·  Y is a space  ·  LB and RB move the caret  ·  Menu is the coloured key");
    let hint = (!room.narrow()).then(|| text(hint).font(font::META).color(t.faint).mt(4.0));
    let panel = col()
        .key("typing")
        .role("dialog")
        .label(tr("Keyboard"))
        .w(w)
        .padding(16.0)
        .mb(12.0)
        .gap(GAP)
        .items_center()
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal_tx(true, Ui::stop_typing)
        // From a real keyboard, Space is a space and not a press of the key with the focus.
        .on_key_preview(|s: &mut Ui, e: &KeyEvent, _| {
            let types = matches!(e.key, Key::Text(_));
            if types {
                s.type_key(e.key.clone());
            }
            types
        })
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .child(head)
        .children(letters)
        .child(last)
        .children(hint);
    // No veil over the page: results show up there while they are being typed for.
    el().key("typing-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .transition(Transition::opacity().combined(Transition::offset(0.0, 16.0)))
        .child(col().size(room.w, room.h).justify_end().items_center().child(panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_sign_of_ascii_can_be_typed() {
        let all: String = [Set::Letters, Set::Signs, Set::Accents].iter().flat_map(|s| s.rows()).collect();
        let missing: String = ('!'..='~').filter(|c| !all.contains(c.to_ascii_lowercase())).collect();
        assert_eq!(missing, "", "a password could have it");
        for set in [Set::Letters, Set::Signs, Set::Accents] {
            assert!(set.rows().iter().all(|r| r.chars().count() == 10), "{set:?} is a grid");
        }
        let typing = Typing { field: Field::Name, set: Set::Accents, capital: true };
        assert_eq!((typing.face('é'), typing.face('ß')), ("É".to_owned(), "ß".to_owned()));
    }
}
