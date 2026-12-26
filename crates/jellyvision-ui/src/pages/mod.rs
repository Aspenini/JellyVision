pub(crate) mod add_to;
mod detail;
pub(crate) use detail::gathers;
mod home;
mod library;
pub(crate) use library::{item_of, letters};
pub(crate) mod live;
mod more;
mod music;
mod player;
pub(crate) use more::PICTURES;
pub(crate) use player::{SPEEDS, control, white};
mod search;
mod settings;
mod sign_in;

use crate::icons::*;
use crate::lang::tr;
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
    let mut room = Room::new(cx.window_size());
    let music = s.watching.as_ref().filter(|w| w.music);
    if music.is_some() {
        room.bar = music::BAR;
    }
    s.room.set(room);
    s.density.set(cx.env().scale);
    s.in_front.set(cx.window_focused());

    s.full.set(cx.is_full_screen());
    let root = el().w_full().h_full().fill(s.theme.bg).directional_focus().on_button(crate::parts::side_turns);
    let root = match (&s.watching, s.stage) {
        (Some(w), _) if !w.music => {
            let player = player::view(s, w, room, cx.is_full_screen());
            root.child(player).children(s.meeting.as_ref().map(|m| crate::together::dialog(s, room, m)))
        }
        (Some(w), _) if s.listening => root.child(music::full(s, w, room)),
        (_, Stage::Starting) => root,
        (_, Stage::SignIn) if s.picking_account() => root.child(crate::who::page(s, room)),
        (_, Stage::SignIn) => root.child(sign_in::view(s, room)),
        (_, Stage::Browsing) if s.leafing.is_some() => {
            let full = cx.is_full_screen();
            root.children(s.leafing.as_ref().map(|l| crate::leaf::view(s, room, l, full)))
        }
        (_, Stage::Browsing) if s.reading.is_some() => {
            let full = cx.is_full_screen();
            root.children(s.reading.as_ref().map(|r| crate::read::view(s, room, r, full)))
        }
        (_, Stage::Browsing) => {
            let page = match s.page() {
                Page::Home => home::view(s, room),
                Page::Library(id) => library::view(s, room, id),
                Page::Detail(id) => detail::view(s, room, id),
                Page::Search => search::view(s, room),
                Page::Live => live::view(s, room),
                Page::Settings => settings::view(s, room),
                Page::Office | Page::Of(_) => crate::manage::view(s, room),
            };
            let enter = Transition::opacity().combined(Transition::offset(0.0, 10.0));
            let page = page.transition(Transition::asymmetric(enter, Transition::opacity()));
            let bar = music.map(|w| music::bar(s, w, room));
            root.child(page)
                .child(rail(s, room))
                .children(bar)
                .children(crate::together::chip(s, room))
                .children(s.adding.as_ref().map(|a| add_to::view(s, room, a)))
                .children(live::open_dialog(s, room))
                .children(s.arranging.then(|| home::dialog(s, room)))
                .children(s.switching.then(|| crate::who::dialog(s, room)))
                .children(crate::manage::dialogs(s, room))
                .children(s.casting.as_ref().map(|c| crate::remote::dialog(s, room, c)))
                .children(s.meeting.as_ref().map(|m| crate::together::dialog(s, room, m)))
        }
    };
    let root = root
        .children(s.acting.as_ref().map(|a| crate::acts::menu(s, room, a)))
        .children(s.typing.as_ref().map(|t| crate::typing::view(s, room, t)))
        .children(s.helping.then(|| crate::help::dialog(s, room)));
    match &s.notice {
        Some((what, _)) => root.child(notice(s, room, what)),
        None => root,
    }
}

/// A page that scrolls, remembering where it was and dimming its scenery on the way down.
pub(crate) fn scroller(s: &Ui, room: Room, key: String) -> El {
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

/// Where the rail leads, in its order.
pub(crate) fn places(s: &Ui) -> Vec<(Page, &'static Icon, String)> {
    let mut places: Vec<(Page, &'static Icon, String)> = vec![
        (Page::Home, &HOME, tr("Home").into()),
        // Before the libraries, which may be more than fit.
        (Page::Search, &SEARCH, tr("Search").into()),
    ];
    places.extend(s.libraries.iter().filter_map(|l| {
        let glyph = match l.collection_type.as_deref() {
            Some("movies" | "musicvideos") => &FILM,
            Some("homevideos" | "photos") => &PHOTO,
            Some("books") => &BOOK,
            Some("tvshows") => &SERIES,
            Some("boxsets") | None => &FOLDER,
            Some("playlists") => &PLAYLIST,
            Some("music") => &MUSIC,
            Some("livetv") => return Some((Page::Live, &LIVE, l.name.clone())),
            // Something the server has learned since.
            _ => return None,
        };
        Some((Page::Library(l.id.clone()), glyph, l.name.clone()))
    }));
    places.extend(s.office.open.then(|| (Page::Office, &OFFICE, tr("Dashboard").into())));
    places.push((Page::Settings, &SETTINGS, tr("Settings").into()));
    places
}

fn rail(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let mut places = places(s);
    // A little closer together before some have to be scrolled to.
    let others = 1 + usize::from(s.account.is_some()) + usize::from(s.network == Network::Offline);
    let tight = !room.narrow() && (places.len() - 1 + others) as f32 * 70.0 > room.h - 30.0;
    let item = |(page, glyph, name): (Page, &'static Icon, String)| {
        // What is opened from the dashboard is still in it.
        let here = *s.page() == page || (page == Page::Office && matches!(s.page(), Page::Of(_)));
        let ink = if here { t.accent } else { t.soft };
        col()
            .key(format!("rail-{}", page.key()))
            .role("button")
            .label(name.clone())
            .a11y_selected(here)
            .size(76.0, if tight { 58.0 } else { 68.0 })
            .gap(if tight { 2.0 } else { 5.0 })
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
    if room.narrow() {
        // As many as there are libraries; what doesn't fit is a swipe away.
        let fits = (places.len() + usize::from(s.account.is_some())) as f32 * 76.0 <= room.w;
        let line = row().key("rail-places").size(room.w, 72.0).items_center();
        let line = line.children(places.into_iter().map(item)).children(crate::who::rail_item(s));
        return el()
            .key("rail")
            .role("navigation")
            .pin(Some(0.0), None, None, Some(0.0))
            .size(room.w, 72.0)
            .fill(t.bg.alpha(0.94))
            .child(if fits { line.justify_evenly() } else { line.px(8.0).scroll_x().scroll_x_wheel(true) });
    }
    let settings = places.pop().expect("settings come last");
    let bar = {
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
    let list = col().key("rail-places").w(room.rail).grow(1.0).min_h(0.0).gap(2.0).items_center();
    let bar = bar.child(list.scroll(ScrollSpec { stick_bottom: false }).children(places.into_iter().map(item)));
    let bar = if s.network == Network::Offline {
        bar.child(
            col()
                .key("offline")
                .role("button")
                .label(tr("Offline. Try the server again"))
                .size(76.0, 68.0)
                .gap(5.0)
                .center()
                .radius(14.0)
                .hover(t.text.alpha(0.08))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut Ui| {
                    s.engine.send(Command::Refresh);
                    s.say(tr("Trying the server again.").into());
                })
                .child(icon(&OFFLINE, 23.0).color(t.soft))
                .child(text(tr("Offline")).font(rune::TextStyle::new(12.0, 560.0)).color(t.soft)),
        )
    } else {
        bar
    };
    bar.children(crate::who::rail_item(s)).child(item(settings))
}

/// The way back, at the top of every page that has one.
pub(crate) fn back_button(s: &Ui) -> Option<El> {
    s.can_go_back().then(|| {
        crate::parts::round(s, "back", &BACK, tr("Back"), false).on_press(|s: &mut Ui, tx: &mut Tx| {
            s.back(tx);
        })
    })
}

fn notice(s: &Ui, room: Room, what: &str) -> El {
    let t = &s.theme;
    row()
        .key("notice")
        .pin(Some(0.0), None, None, Some(room.bar + if room.narrow() { 92.0 } else { 32.0 }))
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
