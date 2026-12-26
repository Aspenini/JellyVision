//! Who is using JellyVision: the accounts on this computer, and changing from one to another.

use crate::art;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{self, Room, button};
use crate::state::{Stage, Ui};
use crate::theme::font;
use jellyvision_core::api::User;
use jellyvision_core::{Account, Command, Password};
use rune::{Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, icon, row, text};
use std::f32::consts::PI;

impl Ui {
    /// The sign-in page starts with who has signed in here before.
    pub(crate) fn picking_account(&self) -> bool {
        self.stage == Stage::SignIn && !self.sign_in.new && !self.config.accounts.is_empty()
    }

    pub(crate) fn choose_account(&mut self, tx: &mut Tx) {
        self.switching = true;
        tx.focus_when_shown("account-0", tx.focus_visible());
    }

    fn switch_to(&mut self, account: Account, tx: &mut Tx) {
        self.switching = false;
        if self.account.as_ref().is_some_and(|a| a.is(&account)) {
            return;
        }
        // First, so that where playback stopped is told to the right account.
        self.forget_session(tx);
        self.account = None;
        self.stage = Stage::Starting;
        self.engine.send(Command::SwitchTo(account));
    }

    /// Signing in to one more account, on the same server unless told otherwise.
    fn add_account(&mut self, tx: &mut Tx) {
        let address = self.account.as_ref().or(self.config.accounts.last()).map(|a| a.server.clone());
        if self.stage == Stage::Browsing {
            self.forget_session(tx);
            self.account = None;
            self.stage = Stage::SignIn;
            self.engine.send(Command::Leave);
            self.adding_account = true;
        }
        self.sign_in.address = TextEdit::new(address.unwrap_or_default());
        self.sign_in.new = true;
        tx.focus_when_shown("sign-in-address", false);
    }

    pub(crate) fn show_accounts(&mut self, tx: &mut Tx) {
        self.engine.send(Command::CancelSignIn);
        self.sign_in = Default::default();
        tx.focus_when_shown("account-0", tx.focus_visible());
    }

    fn sign_in_as(&mut self, user: &User, tx: &mut Tx) {
        self.sign_in.name = TextEdit::new(user.name.clone());
        self.sign_in.password = TextEdit::default();
        if user.has_password == Some(false) {
            self.sign_in.error = None;
            self.sign_in.busy = true;
            self.engine.send(Command::SignIn { name: user.name.clone(), password: Password(String::new()) });
        } else {
            tx.focus("sign-in-password", tx.focus_visible());
        }
    }
}

/// A picture in a circle, or the first letter of the name.
pub(crate) fn face(s: &Ui, id: &str, tag: Option<&str>, name: &str, size: f32) -> El {
    let t = &s.theme;
    // Each has a colour of their own, and keeps it.
    let hue = name.bytes().fold(0u32, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into())) % 6;
    let color = [0x2E7D6B, 0x3D6FB0, 0x8C5BB5, 0xB0573D, 0xA0762A, 0x5B7F3A][hue as usize];
    let frame = el().size(size, size).clip_rounded(size / 2.0).fill(Color::srgb(color)).center();
    let ready = art::person(id, tag).and_then(|image| s.art.get(&s.engine, &image, s.frame.get()));
    match ready {
        Some(ready) => {
            let whole = el().key("picture").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
            frame.fill(t.raised).child(whole.pixels_fit(ready.pixels(), SurfaceFit::Fill))
        }
        None => {
            let first = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            frame.child(text(first).font(TextStyle::new(size * 0.45, 620.0)).color(Color::srgb(0xFFFFFF)))
        }
    }
}

/// Only the server in use can be asked for pictures.
fn account_face(s: &Ui, account: &Account, size: f32) -> El {
    let near = s.account.as_ref().is_some_and(|a| a.server_id == account.server_id);
    face(s, &account.user_id, account.picture.as_deref().filter(|_| near), &account.user_name, size)
}

fn line(s: &Ui, n: usize, account: &Account, w: f32) -> El {
    let t = &s.theme;
    let here = s.account.as_ref().is_some_and(|a| a.is(account));
    let who = account.clone();
    row()
        .key(format!("account-{n}"))
        .role("button")
        .label(trf!("{name} on {server}", name = account.user_name, server = account.server_name))
        .a11y_selected(here)
        .w(w)
        .px(14.0)
        .py(11.0)
        .gap(14.0)
        .items_center()
        .radius(14.0)
        .fill(t.text.alpha(0.05))
        .hover(t.text.alpha(0.1))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.switch_to(who.clone(), tx))
        .child(account_face(s, account, 44.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(account.user_name.clone()).font(font::BUTTON).color(t.text).truncate())
                .child(text(account.server_name.clone()).font(font::META).color(t.faint).truncate()),
        )
        .children(here.then(|| icon(&CHECK, 20.0).color(t.accent)))
}

pub(crate) fn dialog(s: &Ui, room: Room) -> El {
    let w = (room.w - 40.0).min(460.0) - 48.0;
    let known = s.config.accounts.iter().enumerate().map(|(n, a)| line(s, n, a, w));
    let more = row().gap(10.0).flex_wrap().child(
        button(s, "account-new", Some(&PERSON), tr("Another account"), false)
            .on_press(|s: &mut Ui, tx: &mut Tx| s.add_account(tx)),
    );
    let title = ("accounts", tr("Who is watching?"));
    parts::dialog(
        s,
        room,
        title,
        460.0,
        |s| s.switching = false,
        [parts::dialog_list("accounts-list", room, known), more],
    )
}

/// The same choice when nobody is signed in.
pub(crate) fn page(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let w = (room.w - 48.0).min(400.0);
    let known = s.config.accounts.iter().enumerate().map(|(n, a)| line(s, n, a, w));
    let card = col()
        .w(w)
        .gap(18.0)
        .child(text(tr("Who is watching?")).font(font::PAGE).color(t.text))
        .child(col().gap(6.0).children(known))
        .child(
            row().child(
                button(s, "account-new", Some(&PERSON), tr("Another account"), false)
                    .on_press(|s: &mut Ui, tx: &mut Tx| s.add_account(tx)),
            ),
        );
    el().key("accounts-page")
        .w_full()
        .h_full()
        .linear_gradient(PI, [(0.0, t.bg.mix(t.accent, 0.13)), (0.5, t.bg.mix(t.accent, 0.03)), (1.0, t.bg)])
        .child(
            col()
                .w_full()
                .h_full()
                .scroll(ScrollSpec { stick_bottom: false })
                .child(col().w_full().min_h(room.h).py(40.0).items_center().justify_center().child(card)),
        )
}

/// Those a server shows before signing in, to be picked instead of typed.
pub(crate) fn users(s: &Ui, w: f32) -> Option<El> {
    let t = &s.theme;
    let users = &s.sign_in.users;
    (!users.is_empty()).then(|| {
        row().max_w(w).flex_wrap().gap(10.0).children(users.iter().map(|u| {
            let user = u.clone();
            col()
                .key(format!("user-{}", u.id))
                .role("button")
                .label(u.name.clone())
                .w(88.0)
                .py(8.0)
                .gap(7.0)
                .items_center()
                .radius(14.0)
                .hover(t.text.alpha(0.08))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.sign_in_as(&user, tx))
                .child(face(s, &u.id, u.primary_image_tag.as_deref(), &u.name, 56.0))
                .child(text(u.name.clone()).font(font::META).color(t.soft).max_w(80.0).truncate())
        }))
    })
}

/// In the rail, above the settings: whose place this is, and the way to somebody else's.
pub(crate) fn rail_item(s: &Ui) -> Option<El> {
    let t = &s.theme;
    s.account.as_ref().map(|a| {
        col()
            .key("rail-account")
            .role("button")
            .label(trf!("{name}. Change account", name = a.user_name))
            .size(76.0, 68.0)
            .gap(5.0)
            .center()
            .radius(14.0)
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .on_press(Ui::choose_account)
            .child(account_face(s, a, 25.0))
            .child(text(a.user_name.clone()).font(TextStyle::new(12.0, 560.0)).color(t.soft).max_w(70.0).truncate())
    })
}
