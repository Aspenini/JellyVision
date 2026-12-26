use super::settings::field;
use crate::lang::{tr, trf};
use crate::parts::{Room, button};
use crate::state::Ui;
use crate::theme::font;
use crate::typing::{Field, opener, ways_out};
use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use std::f32::consts::PI;

pub(super) fn view(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let w = (room.w - 48.0).min(400.0);
    let form = &s.sign_in;
    let mut card = col().w(w).gap(18.0).child(text("JellyVision").font(font::PAGE).color(t.text));
    let error = form.error.as_ref().map(|e| {
        text(e.clone())
            .key("sign-in-error")
            .role("alert")
            .font(font::BODY)
            .color(if t.dark { Color::srgb(0xFFA59B) } else { Color::srgb(0xA3241B) })
            .max_w(w)
            .wrap()
    });

    if let Some(server) = &form.server {
        card = card
            .child(text(trf!("Sign in to {server}", server = server)).font(font::BODY).color(t.soft).max_w(w).wrap())
            .children(crate::who::users(s, w))
            .child(field(
                s,
                "sign-in-name",
                tr("Name"),
                "",
                &form.name,
                |s| &mut s.sign_in.name,
                |_, tx| tx.focus("sign-in-password", false),
            ))
            .child(password(s))
            .children(error)
            .child(
                row()
                    .gap(10.0)
                    .child(
                        button(s, "sign-in", None, if form.busy { tr("Signing in") } else { tr("Sign in") }, true)
                            .on_press(Ui::submit_password),
                    )
                    .child(button(s, "other-server", None, tr("Other server"), false).on_press(Ui::other_server)),
            );
        if let Some(code) = &form.code {
            card = card.child(
                col()
                    .mt(12.0)
                    .pt(22.0)
                    .gap(6.0)
                    .child(el().h(1.0).w_full().fill(t.line).mb(16.0))
                    .child(text(tr("Or skip the password")).font(font::CARD).color(t.text))
                    .child(
                        text(tr("In a Jellyfin app where you're signed in, open Quick Connect and enter this code."))
                            .font(font::BODY)
                            .color(t.soft)
                            .max_w(w)
                            .wrap(),
                    )
                    .child(text(code.clone()).font(font::CODE).color(t.accent).selectable(true)),
            );
        }
    } else {
        card = card
            .child(
                text(tr("Enter the address of your Jellyfin server.")).font(font::BODY).color(t.soft).max_w(w).wrap(),
            )
            .child(field(
                s,
                "sign-in-address",
                tr("Server address"),
                "jellyfin.example.com",
                &form.address,
                |s| &mut s.sign_in.address,
                |s, _| s.connect(),
            ))
            .children(error)
            .child(
                row()
                    .child(
                        button(s, "connect", None, if form.busy { tr("Connecting") } else { tr("Connect") }, true)
                            .on_press(Ui::connect),
                    )
                    .gap(10.0)
                    .children((!s.config.accounts.is_empty()).then(|| {
                        button(s, "to-accounts", None, tr("Accounts on this computer"), false)
                            .on_press(Ui::show_accounts)
                    })),
            );
    }
    el().key("sign-in-page")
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

fn password(s: &Ui) -> El {
    let t = &s.theme;
    let input = ways_out(rune::text_input(&s.sign_in.password, rune::TextStyle::new(16.0, 460.0)), Field::Password)
        .key("sign-in-password")
        .label(tr("Password"))
        .secure()
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .h(50.0)
        .px(15.0)
        .align_y(rune::Align::Center)
        .radius(12.0)
        .fill(t.text.alpha(0.07))
        .border(1.0, t.line)
        .color(t.text)
        .on_edit(|s: &mut Ui| &mut s.sign_in.password)
        .on_submit(|s: &mut Ui, _: &mut Tx| s.submit_password());
    col().gap(7.0).child(text(tr("Password")).font(font::META).color(t.soft)).child(
        row().w_full().gap(8.0).items_center().child(input).child(opener(s, "sign-in-password", Field::Password)),
    )
}
