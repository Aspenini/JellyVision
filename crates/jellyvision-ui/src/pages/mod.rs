pub(crate) mod add_to;
mod detail;
mod home;
mod library;
mod player;
mod search;
mod settings;
mod sign_in;

use crate::icons::*;
use crate::parts::Room;
use crate::state::{Page, Stage, Ui, dimmed};
use crate::theme::font;
use jellyvision_core::{Command, Network};
use rune::{Cursor, Cx, El, Icon, ScrollSpec, Transition, Tx, col, el, icon, row, text};

pub(crate) fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    cx.zoom(s.config.scale);
    cx.press_on_return();
    cx.focus_ring(3.0, 3.0, s.theme.accent);
    if s.config.reduced_motion {
        cx.reduced_motion(true);
    }
    s.frame.set(s.frame.get() + 1);
    let room = Room::new(cx.window_size());
    s.density.set(cx.env().scale);
    s.in_front.set(cx.window_focused());

    s.full.set(cx.is_full_screen());
    let root = el().w_full().h_full().fill(s.theme.bg).directional_focus();
    let root = match (&s.watching, s.stage) {
        (Some(w), _) => root.child(player::view(s, w, room, cx.is_full_screen())),
        (None, Stage::Starting) => root,
        (None, Stage::SignIn) => root.child(sign_in::view(s, room)),
        (None, Stage::Browsing) => {
            let page = match s.page() {
                Page::Home => home::view(s, room),
                Page::Library(id) => library::view(s, room, id),
                Page::Detail(id) => detail::view(s, room, id),
                Page::Search => search::view(s, room),
                Page::Settings => settings::view(s, room),
            };
            let enter = Transition::opacity().combined(Transition::offset(0.0, 10.0));
            let page = page.transition(Transition::asymmetric(enter, Transition::opacity()));
            root.child(page).child(rail(s, room)).children(s.adding.as_ref().map(|a| add_to::view(s, room, a)))
        }
    };
    match &s.notice {
        Some((what, _)) => root.child(notice(s, room, what)),
        None => root,
    }
}

/// A page that scrolls, remembering where it was and dimming its scenery on the way down.
fn scroller(s: &Ui, room: Room, key: String) -> El {
    let (scrolls, scenery, name) = (s.scrolls.clone(), s.scenery.clone(), key.clone());
    col()
        .key(key)
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_margin(110.0)
        .on_scroll_offset(move |at| {
            let y = at.offset[1];
            if scrolls.borrow_mut().insert(name.clone(), y) != Some(y) {
                scenery.set(dimmed(y));
            }
        })
}

fn rail(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let mut places: Vec<(Page, &'static Icon, String)> = vec![(Page::Home, &HOME, "Home".into())];
    places.extend(s.libraries.iter().filter_map(|l| {
        let glyph = match l.collection_type.as_deref() {
            Some("movies" | "homevideos" | "musicvideos") => &FILM,
            Some("tvshows") => &SERIES,
            Some("boxsets") | None => &FOLDER,
            Some("playlists") => &PLAYLIST,
            // Music, books, photos and live television aren't for this app.
            _ => return None,
        };
        Some((Page::Library(l.id.clone()), glyph, l.name.clone()))
    }));
    let most = if room.narrow() { 3 } else { 1 + ((room.h - 300.0) / 72.0).max(1.0) as usize };
    places.truncate(most);
    places.push((Page::Search, &SEARCH, "Search".into()));
    let settings = (Page::Settings, &SETTINGS, "Settings".to_owned());
    let item = |(page, glyph, name): (Page, &'static Icon, String)| {
        let here = *s.page() == page;
        let ink = if here { t.accent } else { t.soft };
        col()
            .key(format!("rail-{}", page.key()))
            .role("button")
            .label(name.clone())
            .a11y_selected(here)
            .size(76.0, 68.0)
            .gap(5.0)
            .center()
            .radius(14.0)
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.go(page.clone(), tx))
            .child(icon(glyph, 23.0).color(ink))
            .child(
                text(name)
                    .font(rune::TextStyle::new(12.0, 560.0))
                    .color(ink)
                    .max_w(74.0)
                    .wrap()
                    .max_lines(2)
                    .align(rune::Align::Center),
            )
    };
    let bar = if room.narrow() {
        places.push(settings);
        return row()
            .key("rail")
            .role("navigation")
            .pin(Some(0.0), None, None, Some(0.0))
            .size(room.w, 72.0)
            .items_center()
            .justify_evenly()
            .fill(t.bg.alpha(0.94))
            .children(places.into_iter().map(item));
    } else {
        col()
            .key("rail")
            .role("navigation")
            .pin(Some(0.0), Some(0.0), None, None)
            .size(room.rail, room.h)
            .py(15.0)
            .gap(2.0)
            .items_center()
            .linear_gradient(
                std::f32::consts::FRAC_PI_2,
                [(0.0, t.bg), (0.75, t.bg.alpha(0.94)), (1.0, t.bg.alpha(0.0))],
            )
    };
    let bar = bar.children(places.into_iter().map(item)).child(el().grow(1.0));
    let bar = if s.network == Network::Offline {
        bar.child(
            col()
                .key("offline")
                .role("button")
                .label("Offline. Try the server again")
                .size(76.0, 68.0)
                .gap(5.0)
                .center()
                .radius(14.0)
                .hover(t.text.alpha(0.08))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut Ui| {
                    s.engine.send(Command::Refresh);
                    s.say("Trying the server again.".into());
                })
                .child(icon(&OFFLINE, 23.0).color(t.soft))
                .child(text("Offline").font(rune::TextStyle::new(12.0, 560.0)).color(t.soft)),
        )
    } else {
        bar
    };
    bar.child(item(settings))
}

/// The way back, at the top of every page that has one.
fn back_button(s: &Ui) -> Option<El> {
    s.can_go_back().then(|| {
        crate::parts::round(s, "back", &BACK, "Back", false).on_press(|s: &mut Ui, tx: &mut Tx| {
            s.back(tx);
        })
    })
}

fn notice(s: &Ui, room: Room, what: &str) -> El {
    let t = &s.theme;
    row()
        .key("notice")
        .pin(Some(0.0), None, None, Some(if room.narrow() { 92.0 } else { 32.0 }))
        .w(room.w)
        .justify_center()
        .inert()
        .child(
            row()
                .role("status")
                .max_w(room.w - 40.0)
                .px(20.0)
                .py(13.0)
                .radius(14.0)
                .fill(t.raised)
                .border(1.0, t.line)
                .shadow(8.0, 28.0, rune::Color::srgba(0x0000_0066))
                .child(text(what.to_owned()).font(font::BODY).color(t.text).wrap().max_w(room.w - 80.0)),
        )
}
