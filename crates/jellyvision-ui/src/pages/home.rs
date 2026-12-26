use super::scroller;
use crate::acts::acts;
use crate::format;
use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{
    CAPTION, Room, Tile, button, cover_height, dialog_list, empty, facts, round, scenery, shelf, toggle,
};
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::{HomeRow, HomeRowKind, Item, ItemKind, Network};
use rune::{El, Tx, col, el, row, text};

/// A row's id, its name, and whether it is shown.
type Place = (String, String, bool);

impl Ui {
    /// Every row the home page can have, in the order they are wanted.
    fn home_places(&self) -> Vec<Place> {
        let mut all = vec![
            ("resume".to_owned(), tr("Continue watching").to_owned()),
            ("next".to_owned(), tr("Next up").to_owned()),
        ];
        // A library without a type may have anything in it.
        let kind = |l: &Item| l.collection_type.clone();
        if self.libraries.iter().any(|l| matches!(kind(l).as_deref(), Some("books") | None)) {
            all.push(("listening".to_owned(), tr("Continue listening").to_owned()));
            all.push(("reading".to_owned(), tr("Continue reading").to_owned()));
        }
        let libraries = self.libraries.iter().filter(|l| jellyvision_core::shows_latest(l));
        all.extend(libraries.map(|l| (format!("latest-{}", l.id), trf!("New in {library}", library = l.name))));
        all.sort_by_key(|(id, _)| self.home_rank(id));
        all.into_iter().map(|(id, name)| (id.clone(), name, !self.config.home_hidden.contains(&id))).collect()
    }

    fn home_rank(&self, id: &str) -> usize {
        self.config.home_order.iter().position(|o| o == id).unwrap_or(usize::MAX)
    }

    /// The rows there are, without the hidden ones and in the order they are wanted.
    pub(crate) fn arranged(&self) -> Vec<HomeRow> {
        let mut rows = self.rows.clone();
        rows.retain(|r| !self.config.home_hidden.contains(&r.id()));
        rows.sort_by_key(|r| self.home_rank(&r.id()));
        rows
    }

    pub(crate) fn arrange_home(&mut self, tx: &mut Tx) {
        self.arranging = true;
        tx.focus_when_shown("home-close", tx.focus_visible());
    }

    fn move_home_row(&mut self, at: usize, down: bool) {
        let mut order: Vec<String> = self.home_places().into_iter().map(|p| p.0).collect();
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < order.len() {
            order.swap(at, to);
            self.configure(|c| c.home_order = order);
            self.home = Some(self.arranged());
        }
    }

    fn toggle_home_row(&mut self, id: String) {
        self.configure(|c| match c.home_hidden.iter().position(|h| *h == id) {
            Some(at) => drop(c.home_hidden.remove(at)),
            None => c.home_hidden.push(id),
        });
        self.home = Some(self.arranged());
    }
}

pub(super) fn dialog(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(520.0) - 48.0;
    let lines = s.home_places().into_iter().enumerate().map(|(n, (id, name, shown))| {
        let toggled = id.clone();
        let small = |key: &str, glyph, label: &str| {
            round(s, &format!("home-{key}-{id}"), glyph, &format!("{label}: {name}"), false).size(40.0, 40.0)
        };
        row()
            .key(format!("home-line-{id}"))
            .w(w)
            .h(52.0)
            .gap(8.0)
            .items_center()
            .child(
                text(name.clone())
                    .font(font::CARD)
                    .color(if shown { t.text } else { t.faint })
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(small("up", &UP, tr("Up")).on_press(move |s: &mut Ui| s.move_home_row(n, false)))
            .child(small("down", &DOWN, tr("Down")).on_press(move |s: &mut Ui| s.move_home_row(n, true)))
            .child(
                toggle(s, &format!("home-show-{id}"), &name, shown)
                    .on_press(move |s: &mut Ui| s.toggle_home_row(toggled.clone())),
            )
    });
    let about = text(tr("What is on it, and in which order. A row without titles shows up once it has some."));
    let about = about.font(font::BODY).color(t.soft).max_w(w).wrap();
    let list = dialog_list("home-list", room, lines);
    crate::parts::dialog(s, room, ("home", tr("Home page")), 520.0, |s| s.arranging = false, [about, list])
}

pub(super) fn view(s: &Ui, room: Room) -> El {
    let page = el().key("home").pin(Some(0.0), Some(0.0), None, None).size(room.w, room.h);
    let Some(rows) = &s.home else { return page };
    let arrange = || button(s, "home-arrange", None, tr("Change this page"), false).on_press(Ui::arrange_home);
    if rows.is_empty() && !s.rows.is_empty() {
        let why = empty(s, tr("Everything here is hidden"), tr("Choose what you'd like to see on this page."));
        return page.child(col().pl(room.left()).pt(room.h * 0.35).gap(20.0).child(why).child(row().child(arrange())));
    }
    if rows.is_empty() {
        let message = if s.network == Network::Offline {
            empty(
                s,
                tr("The server can't be reached"),
                tr("Nothing has been stored on this computer yet. This page fills in as soon as the server answers."),
            )
        } else {
            empty(
                s,
                tr("Nothing here yet"),
                tr("Films and series show up here once your server has some in its libraries."),
            )
        };
        return page.child(row().pl(room.left()).pt(room.h * 0.35).child(message));
    }
    let top = (room.h * if room.narrow() { 0.62 } else { 0.6 }).clamp(330.0, 860.0);
    let mut body = scroller(s, room, Page::Home.key()).child(
        col()
            .h(top)
            .w_full()
            .pl(room.left())
            .pr(room.gutter)
            .pb(26.0)
            .justify_end()
            .children(s.spotlight.shown.as_ref().map(|i| spotlight(s, room, i))),
    );
    for (n, r) in rows.iter().enumerate() {
        let wide = matches!(r.kind, HomeRowKind::Resume | HomeRowKind::NextUp);
        let w = if wide { room.wide() } else { room.poster() };
        let kind = r.items.first().map_or(ItemKind::Movie, |i| i.kind);
        let h = if wide { w * 9.0 / 16.0 } else { cover_height(kind, w) };
        let (key, title, more) = match r.kind {
            HomeRowKind::Resume => ("resume".to_owned(), tr("Continue watching").to_owned(), None),
            HomeRowKind::NextUp => ("next".to_owned(), tr("Next up").to_owned(), None),
            HomeRowKind::Listening => (r.id(), tr("Continue listening").to_owned(), None),
            HomeRowKind::Reading => (r.id(), tr("Continue reading").to_owned(), None),
            HomeRowKind::Latest => (
                format!("latest-{}", r.library),
                trf!("New in {library}", library = r.library_name),
                Some(Page::Library(r.library.clone())),
            ),
        };
        let prefix = key.clone();
        let item = move |s: &Ui, i: usize| s.home.as_ref().and_then(|rows| rows.get(n)?.items.get(i)).cloned();
        let cards = shelf(
            s,
            room,
            &key,
            Some((&title, more)),
            r.items.len(),
            (w, h + CAPTION),
            move |s, i| {
                let id =
                    s.home.as_ref().and_then(|rows| Some(rows.get(n)?.items.get(i)?.id.as_str())).unwrap_or_default();
                format!("{prefix}:{id}").into()
            },
            move |s, i| {
                let Some(it) = item(s, i) else { return el() };
                let tile = if wide { Tile::wide(s, &it, w) } else { Tile::poster(s, &it, w) };
                let (hovered, focused, opened) = (it.clone(), it.clone(), it.clone());
                acts(tile.build(s, w, h), &it)
                    .on_press(move |s: &mut Ui, tx: &mut Tx| s.enter(&opened, tx))
                    .on_hover_change(move |s: &mut Ui, inside, tx| {
                        if inside {
                            s.consider(&hovered, false, tx);
                        } else {
                            tx.live_only();
                        }
                    })
                    .on_focus_change(move |s: &mut Ui, focus, tx| {
                        if focus {
                            s.consider(&focused, true, tx);
                        }
                    })
            },
        );
        body = body.child(cards.mb(20.0));
    }
    page.child(scenery(s, room, s.spotlight.shown.as_ref()))
        .child(body.child(row().pl(room.left()).child(arrange())).child(el().h(room.foot())))
}

fn spotlight(s: &Ui, room: Room, item: &Item) -> El {
    let t = &s.theme;
    let small = room.w < 1000.0;
    let w = (room.content() * if room.narrow() { 1.0 } else { 0.6 }).min(720.0);
    let mut out = col().key(format!("spotlight-{}", item.id)).w(w).gap(14.0).child(
        text(format::title(item).to_owned())
            .font(if small { font::HERO_SMALL } else { font::HERO })
            .color(t.text)
            .max_w(w)
            .wrap()
            .max_lines(2),
    );
    out = out.child(facts(t, format::facts(item)));
    if let Some(overview) = item.overview.as_deref().filter(|o| !o.is_empty() && room.h > 560.0) {
        out =
            out.child(text(overview.to_owned()).font(font::BODY).color(t.soft).max_w(w.min(600.0)).wrap().max_lines(3));
    }
    let (playable, open) = (item.clone(), item.clone());
    let label = match (item.kind, format::left(item)) {
        (_, Some(left)) => trf!("Resume  ·  {left}", left = left),
        (ItemKind::Episode, None) => trf!("Play {n}", n = format::episode_number(item).unwrap_or_default()),
        _ => tr("Play").into(),
    };
    let mut buttons = row().gap(10.0).mt(6.0);
    if item.kind.is_playable() {
        buttons = buttons.child(
            button(s, "play", Some(&PLAY), label, true)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.play(&playable, false, tx)),
        );
    }
    out.child(
        buttons.child(
            button(s, "about", None, if item.kind == ItemKind::Photo { tr("Open") } else { tr("Details") }, false)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.enter(&open, tx)),
        ),
    )
}
