//! The dialog that puts something into a playlist.

use super::settings::field;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{Room, button};
use crate::state::Ui;
use crate::theme::font;
use jellyvision_core::{AddTo, Command, Item};
use rune::{Color, Cursor, El, ScrollSpec, TextEdit, Transition, Tx, col, el, icon, row, text};

pub(crate) struct Adding {
    items: Vec<String>,
    title: String,
    pub name: TextEdit,
    /// `None` until the server has said.
    playlists: Option<Vec<Item>>,
}

impl Ui {
    pub(crate) fn add_to_playlist(&mut self, item: &Item, tx: &mut Tx) {
        self.adding = Some(Adding {
            items: vec![item.id.clone()],
            title: item.name.clone(),
            name: TextEdit::default(),
            playlists: None,
        });
        self.engine.send(Command::Playlists);
        tx.focus_when_shown("add-to-name", false);
    }

    pub(crate) fn playlists_known(&mut self, all: Vec<Item>) {
        if let Some(a) = &mut self.adding {
            a.playlists = Some(all);
        }
    }

    fn add_into(&mut self, playlist: AddTo) {
        if let Some(a) = self.adding.take() {
            self.engine.send(Command::AddToPlaylist { playlist, items: a.items });
        }
    }

    /// The name being typed for a playlist that doesn't exist yet.
    pub(crate) fn new_playlist(&mut self) -> Option<&mut TextEdit> {
        self.adding.as_mut().map(|a| &mut a.name)
    }

    pub(crate) fn add_into_new(&mut self) {
        let name = self.adding.as_ref().map(|a| a.name.text.trim().to_owned()).unwrap_or_default();
        if !name.is_empty() {
            self.add_into(AddTo::New(name));
        }
    }
}

pub(super) fn view(s: &Ui, room: Room, a: &Adding) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(440.0);
    let inner = w - 48.0;
    let known = match &a.playlists {
        None => col().child(text(tr("Asking the server for your playlists.")).font(font::BODY).color(t.soft)),
        Some(all) => col()
            .key("add-to-list")
            .max_h((room.h - 400.0).max(120.0))
            .scroll(ScrollSpec { stick_bottom: false })
            .children(all.iter().map(|p| {
                let (id, name) = (p.id.clone(), p.name.clone());
                row()
                    .key(format!("add-to-{}", p.id))
                    .role("button")
                    .label(trf!("Add to {name}", name = p.name))
                    .w(inner)
                    .h(46.0)
                    .px(12.0)
                    .gap(12.0)
                    .items_center()
                    .radius(10.0)
                    .hover(t.text.alpha(0.08))
                    .focusable(true)
                    .focus_ring(2.5, -2.0, t.accent)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut Ui| s.add_into(AddTo::Known { id: id.clone(), name: name.clone() }))
                    .child(icon(&PLAYLIST, 20.0).color(t.soft))
                    .child(text(p.name.clone()).font(font::CARD).color(t.text).truncate())
            })),
    };
    let dialog = col()
        .key("add-to")
        .role("dialog")
        .label(trf!("Add {title} to a playlist", title = a.title))
        .w(w)
        .padding(24.0)
        .gap(16.0)
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.adding = None)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .child(text(tr("Add to a playlist")).font(font::HEADING).color(t.text))
        .child(text(a.title.clone()).font(font::BODY).color(t.soft).max_w(inner).truncate())
        .child(field(
            s,
            "add-to-name",
            tr("New playlist"),
            tr("Its name"),
            &a.name,
            |s| match &mut s.adding {
                Some(a) => &mut a.name,
                // Typed into a dialog that has just closed.
                None => &mut s.query,
            },
            |s, _| s.add_into_new(),
        ))
        .child(
            row()
                .gap(10.0)
                .child(button(s, "add-to-create", None, tr("Create"), true).on_press(Ui::add_into_new))
                .child(button(s, "add-to-cancel", None, tr("Cancel"), false).on_press(|s: &mut Ui| s.adding = None)),
        )
        .child(known);
    el().key("add-to-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0).alpha(0.55))
        .transition(Transition::opacity())
        .center()
        .child(dialog)
}
