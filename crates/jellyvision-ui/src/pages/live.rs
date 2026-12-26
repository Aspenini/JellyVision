//! Live television: what is on now, the guide, recordings, and what is going to be recorded.

use super::scroller;
use crate::art;
use crate::format;
use crate::icons::*;
use crate::lang::{later, tr, trf};
use crate::parts::{CAPTION, GAP, Room, Tile, button, choices, empty, picture, progress_bar, round};
use crate::queue::Repeat;
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::{Channel, Command, Event, Guide, Item, ItemKind, Record, Show, api::Timer, api::moment};
use rune::{Color, Cursor, El, ScrollSpec, Transition, Tx, col, el, icon, row, text};
use std::cell::Cell;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Now,
    Guide,
    Recordings,
    Schedule,
}

const TABS: [(Tab, &str); 4] = [
    (Tab::Now, later("On now")),
    (Tab::Guide, later("Guide")),
    (Tab::Recordings, later("Recordings")),
    (Tab::Schedule, later("Scheduled")),
];

const HALF_HOUR: i64 = 1800;
const DAY: i64 = 24 * 3600;
/// What is asked for at a time: more than any window shows, for the page to have it at hand.
const SPAN: i64 = 6 * 3600;
/// Seconds between two looks at the clock, and between two questions to the server.
const LOOK: f64 = 20.0;
const ASK: f64 = 300.0;

/// A programme somebody wants to know more about.
pub(crate) struct Showing {
    channel: Item,
    show: Show,
}

#[derive(Default)]
pub(crate) struct LiveTv {
    tab: Tab,
    pub guide: Option<Guide>,
    /// How much later than now the guide starts, in seconds.
    ahead: i64,
    recordings: Option<Vec<Item>>,
    /// Single programmes, and series.
    schedule: Option<(Vec<Timer>, Vec<Timer>)>,
    failed: Option<String>,
    pub(crate) showing: Option<Showing>,
    look: f64,
    asked: f64,
    /// Seconds the guide has room for, noted by the view.
    span: Cell<i64>,
}

impl Ui {
    /// What is on a channel at this moment, as far as is known.
    pub(crate) fn on_now(&self, channel: &str) -> Option<&Show> {
        let guide = self.live.guide.as_ref()?;
        guide.channels.iter().find(|c| c.item.id == channel)?.on_at(format::now())
    }

    pub(crate) fn load_live(&mut self) {
        self.live.asked = self.clock;
        match self.live.tab {
            Tab::Now | Tab::Guide => self.ask_guide(),
            Tab::Recordings => self.engine.send(Command::Recordings),
            Tab::Schedule => self.engine.send(Command::Schedule),
        }
    }

    fn start_of_guide(&self) -> i64 {
        format::now().div_euclid(HALF_HOUR) * HALF_HOUR + self.live.ahead
    }

    fn ask_guide(&mut self) {
        self.live.asked = self.clock;
        let from = self.start_of_guide();
        self.engine.send(Command::Guide { from, to: from + SPAN });
    }

    /// Time goes by on the page even if nothing else happens.
    pub(crate) fn follow_live(&mut self, tx: &mut Tx) -> bool {
        let watching = self.watching.as_ref().is_some_and(|w| w.live);
        if !watching && (self.player_in_front() || *self.page() != Page::Live) {
            return false;
        }
        let due = self.clock >= self.live.look;
        if due {
            self.live.look = self.clock + LOOK;
            let old = self.clock - self.live.asked >= ASK;
            if watching || matches!(self.live.tab, Tab::Now | Tab::Guide) {
                let from = self.live.guide.as_ref().map(|g| g.from);
                if old || from.is_some_and(|f| f != self.start_of_guide()) {
                    self.ask_guide();
                }
            } else if old {
                self.load_live();
            }
        }
        tx.wake_after(Duration::from_secs_f64((self.live.look - self.clock).max(0.1)));
        due
    }

    pub(crate) fn on_live(&mut self, event: Event) {
        self.live.failed = None;
        match event {
            Event::Guide(guide) => {
                if let Some(open) = &mut self.live.showing
                    && let Some(channel) = guide.channels.iter().find(|c| c.item.id == open.channel.id)
                    && let Some(show) = channel.shows.iter().find(|s| s.item.id == open.show.item.id)
                {
                    open.show = show.clone();
                }
                self.live.guide = Some(guide);
            }
            Event::Recordings(all) => self.live.recordings = Some(all),
            Event::Schedule { timers, series } => self.live.schedule = Some((timers, series)),
            Event::LiveFailed(e) => self.live.failed = Some(crate::trouble::reason(&e)),
            Event::Recorded(what) => {
                self.say(
                    match what {
                        Record::Once(_) => tr("It will be recorded."),
                        Record::Series(_) => tr("The series will be recorded."),
                        Record::Cancel(_) | Record::CancelSeries(_) => tr("It won't be recorded any more."),
                    }
                    .into(),
                );
                self.ask_guide();
                if self.live.tab == Tab::Schedule {
                    self.load_live();
                }
            }
            _ => {}
        }
    }

    /// Watches a channel. The others follow it, and it follows the last.
    pub(crate) fn tune(&mut self, channel: &str, tx: &mut Tx) {
        let Some(guide) = &self.live.guide else { return };
        let Some(at) = guide.channels.iter().position(|c| c.item.id == channel) else { return };
        let all = guide.channels.iter().map(|c| c.item.clone()).collect();
        self.live.showing = None;
        if std::mem::take(&mut self.live.ahead) != 0 {
            // The player wants to say what is on.
            self.ask_guide();
        }
        self.play_all(all, at, false, tx);
        if let Some(q) = &mut self.queue {
            q.repeat = Repeat::All;
        }
    }

    fn look_ahead(&mut self, ahead: i64) {
        self.live.ahead = ahead.clamp(-DAY, 14 * DAY);
        self.ask_guide();
    }

    fn love_channel(&mut self, id: &str) {
        let Some(guide) = &mut self.live.guide else { return };
        let mut channels = guide.channels.to_vec();
        let Some(channel) = channels.iter_mut().find(|c| c.item.id == id) else { return };
        let on = !channel.item.user_data.is_favorite;
        channel.item.user_data.is_favorite = on;
        guide.channels = channels.into();
        self.engine.send(Command::SetFavorite(id.to_owned(), on));
    }
}

pub(super) fn view(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let live = &s.live;
    let head = col()
        .pl(room.left())
        .pr(room.gutter)
        .pt(34.0)
        .pb(22.0)
        .gap(18.0)
        .child(text(tr("Live TV")).font(font::PAGE).color(t.text))
        .child(choices(s, "live", tr("Show"), &TABS, live.tab, |s, tab, tx| {
            s.live.tab = tab;
            s.live.failed = None;
            if tab == Tab::Now {
                s.live.ahead = 0;
            }
            tx.scroll_to_instant(Page::Live.key(), 0.0, 0.0);
            s.load_live();
        }))
        .children((live.tab == Tab::Guide).then(|| times(s, room)));
    let page = scroller(s, room, Page::Live.key()).child(head);
    let message = |title: &str, detail: &str| row().pl(room.left()).pt(20.0).child(empty(s, title, detail));
    let body = match (live.tab, &live.failed) {
        (Tab::Now | Tab::Guide, _) if live.guide.is_some() => {
            let guide = live.guide.as_ref().expect("just looked");
            if guide.channels.is_empty() {
                message(
                    tr("No channels"),
                    tr("They show up here once your server has a tuner or a list of channels set up."),
                )
            } else if live.tab == Tab::Now {
                on_now(room, guide)
            } else {
                programme(s, room, guide)
            }
        }
        (Tab::Recordings, _) if live.recordings.is_some() => match live.recordings.as_deref() {
            None | Some([]) => {
                message(tr("Nothing recorded yet"), tr("Pick a programme in the guide to have it recorded."))
            }
            Some(all) => recordings(s, room, all),
        },
        (Tab::Schedule, _) if live.schedule.is_some() => match &live.schedule {
            Some((timers, series)) if !timers.is_empty() || !series.is_empty() => schedule(s, room, timers, series),
            _ => {
                message(tr("Nothing is going to be recorded"), tr("Pick a programme in the guide to have it recorded."))
            }
        },
        (_, Some(why)) => message(tr("This can't be shown"), why),
        _ => el(),
    };
    page.child(body).child(el().h(room.foot()))
}

fn logo(s: &Ui, channel: &Item, w: f32, h: f32) -> El {
    let image = art::poster_of(channel, w * s.density.get());
    picture(s, image.as_ref(), w, h, ItemKind::TvChannel).clip_rounded(7.0)
}

fn name_of(channel: &Item) -> String {
    match &channel.channel_number {
        Some(n) => format!("{n}  {}", channel.name),
        None => channel.name.clone(),
    }
}

/// A list of all channels with what is on.
fn on_now(room: Room, guide: &Guide) -> El {
    const H: f32 = 76.0;
    let w = room.content();
    let now = format::now();
    let get = |s: &Ui, i: usize| s.live.guide.as_ref().and_then(|g| g.channels.get(i)).cloned();
    col()
        .key("channels")
        .w_full()
        .pl(room.left())
        .pr(room.gutter)
        .virtual_grid(
            guide.channels.len(),
            (w, H),
            |s: &Ui, i| {
                let channel = s.live.guide.as_ref().and_then(|g| g.channels.get(i));
                channel.map(|c| c.item.id.as_str()).unwrap_or_default().into()
            },
            move |s: &Ui, i| {
                get(s, i).map_or_else(el, |c| row().w(w).h(H).items_center().child(channel(s, &c, now, w)))
            },
        )
        .virtual_grid_cols(1)
        .virtual_rows_version((guide.from, now / 20, w as u32, loved(guide)))
        .virtual_overscan(0.75, 1.0)
}

/// Changes with every heart given or taken.
fn loved(guide: &Guide) -> Vec<bool> {
    guide.channels.iter().map(|c| c.item.user_data.is_favorite).collect()
}

fn channel(s: &Ui, c: &Channel, now: i64, w: f32) -> El {
    let t = &s.theme;
    let id = c.item.id.clone();
    let narrow = w < 600.0;
    let show = c.on_at(now);
    let what = show.map_or_else(|| tr("Nothing is known about what is on").to_owned(), |x| title(&x.item));
    let bar = if narrow { 0.0 } else { 150.0 };
    let line = row()
        .key(format!("channel-{id}"))
        .role("button")
        .label(trf!("Watch {channel}: {what}", channel = c.item.name, what = what))
        .grow(1.0)
        .min_w(0.0)
        .h(68.0)
        .px(8.0)
        .gap(16.0)
        .items_center()
        .radius(12.0)
        .hover(t.text.alpha(0.06))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.tune(&id, tx))
        .child(logo(s, &c.item, 78.0, 52.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(what).font(font::CARD).color(if show.is_some() { t.text } else { t.soft }).truncate())
                .child(text(name_of(&c.item)).font(font::META).color(t.faint).truncate()),
        )
        .children(show.map(|x| {
            let part = (now - x.start) as f32 / (x.end - x.start) as f32;
            let left = ((x.end - now) as f64 / 60.0).ceil();
            let times = format!("{} – {}", format::time(x.start), format::time(x.end));
            col()
                .gap(7.0)
                .items_end()
                .child(text(times).font(font::TIME).color(t.soft))
                .children((bar > 0.0).then(|| {
                    el().size(bar, 4.0)
                        .radius(2.0)
                        .fill(t.text.alpha(0.16))
                        .child(el().size((bar * part).max(4.0), 4.0).radius(2.0).fill(t.accent))
                }))
                .children(
                    (bar == 0.0).then(|| text(trf!("{left} min left", left = left)).font(font::META).color(t.faint)),
                )
        }));
    let (id, loved) = (c.item.id.clone(), c.item.user_data.is_favorite);
    let heart = round(
        s,
        &format!("love-{id}"),
        if loved { &HEART_FULL } else { &HEART },
        if loved { tr("Remove from favourites") } else { tr("Add to favourites") },
        loved,
    );
    let heart = heart.size(40.0, 40.0).fill(t.text.alpha(0.0)).on_press(move |s: &mut Ui| s.love_channel(&id));
    row().w(w).gap(4.0).items_center().child(line).child(heart)
}

fn title(show: &Item) -> String {
    match show.episode_title.as_deref().filter(|e| !e.is_empty()) {
        Some(episode) => format!("{}: {episode}", show.name),
        None => show.name.clone(),
    }
}

// ---- Guide ----

/// The day the guide is at, and the way to others.
fn times(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let from = s.live.guide.as_ref().map_or_else(format::now, |g| g.from);
    let ahead = s.live.ahead;
    let step = |key: &str, glyph, label: &str, by: fn(&Ui) -> i64| {
        round(s, key, glyph, label, false)
            .size(38.0, 38.0)
            .on_press(move |s: &mut Ui| s.look_ahead(s.live.ahead + by(s)))
    };
    let days: Vec<(i64, String)> = (0..if room.narrow() { 3 } else { 7 })
        .map(|n| {
            let name = match n {
                0 => tr("Today").to_owned(),
                1 => tr("Tomorrow").to_owned(),
                n => format::weekday(format::now() + n * DAY),
            };
            (n, name)
        })
        .collect();
    let days: Vec<_> = days.iter().map(|(n, name)| (*n, name.as_str())).collect();
    row()
        .gap(16.0)
        .flex_wrap()
        .items_center()
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(step("guide-earlier", &LEFT, tr("Earlier"), |s| -s.live.span.get()))
                .child(step("guide-later", &RIGHT, tr("Later"), |s| s.live.span.get()))
                .child(row().w(128.0).pl(6.0).child(
                    text(format!("{} {}", format::weekday(from), format::time(from))).font(font::TIME).color(t.soft),
                )),
        )
        .child(choices(s, "guide-day", tr("Day"), &days, ahead.max(0) / DAY, |s, day, _| s.look_ahead(day * DAY)))
}

fn programme(s: &Ui, room: Room, guide: &Guide) -> El {
    const H: f32 = 66.0;
    let t = &s.theme;
    let w = room.content();
    let side = if room.narrow() { 92.0 } else { 188.0 };
    let line = w - side;
    // Half an hour stays readable; how many fit is up to the window.
    let halves = ((line / 170.0) as i64).clamp(1, SPAN / HALF_HOUR);
    let span = halves * HALF_HOUR;
    s.live.span.set(span);
    let from = guide.from;
    let now = format::now();
    let heads = (0..halves).map(|n| {
        let x = side + line * n as f32 / halves as f32;
        text(format::time(from + n * HALF_HOUR)).font(font::TIME).color(t.faint).pin(
            Some(x + 4.0),
            Some(4.0),
            None,
            None,
        )
    });
    let hand = (now >= from && now < from + span).then(|| {
        let x = side + line * (now - from) as f32 / span as f32;
        el().pin(Some(x - 1.0), Some(22.0), None, None).size(2.0, 8.0).radius(1.0).fill(t.accent).a11y_hidden()
    });
    let get = |s: &Ui, i: usize| s.live.guide.as_ref().and_then(|g| g.channels.get(i)).cloned();
    let rows = col()
        .key("guide")
        .w_full()
        .pl(room.left())
        .pr(room.gutter)
        .virtual_grid(
            guide.channels.len(),
            (w, H),
            |s: &Ui, i| {
                let channel = s.live.guide.as_ref().and_then(|g| g.channels.get(i));
                channel.map(|c| c.item.id.as_str()).unwrap_or_default().into()
            },
            move |s: &Ui, i| get(s, i).map_or_else(el, |c| guide_row(s, &c, (side, line, H), (from, span), now)),
        )
        .virtual_grid_cols(1)
        .virtual_rows_version((from, now / 60, w as u32, marked(guide)))
        .virtual_overscan(0.75, 1.0);
    col().w_full().child(row().pl(room.left()).child(el().size(w, 34.0).children(heads).children(hand))).child(rows)
}

/// Changes with everything that is set to be recorded.
fn marked(guide: &Guide) -> Vec<(usize, bool)> {
    let all = guide.channels.iter().flat_map(|c| &c.shows).enumerate();
    all.filter(|(_, x)| is_recorded(&x.item)).map(|(n, x)| (n, x.item.timer_id.is_some())).collect()
}

fn is_recorded(show: &Item) -> bool {
    show.timer_id.is_some() || show.series_timer_id.is_some()
}

fn guide_row(s: &Ui, c: &Channel, (side, line, h): (f32, f32, f32), (from, span): (i64, i64), now: i64) -> El {
    let t = &s.theme;
    let id = c.item.id.clone();
    let compact = side < 120.0;
    let station = row()
        .key(format!("channel-{id}"))
        .role("button")
        .label(trf!("Watch {channel}", channel = c.item.name))
        .size(side - 8.0, h - 6.0)
        .gap(10.0)
        .px(6.0)
        .items_center()
        .radius(10.0)
        .hover(t.text.alpha(0.06))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.tune(&id, tx))
        .children((!compact).then(|| logo(s, &c.item, 60.0, 40.0)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .children(c.item.channel_number.clone().map(|n| text(n).font(font::META).color(t.faint)))
                .child(text(c.item.name.clone()).font(font::META).color(t.text).truncate()),
        );
    let x = |at: i64| line * ((at - from) as f32 / span as f32).clamp(0.0, 1.0);
    let shows = c.shows.iter().filter(|p| p.end > from && p.start < from + span).map(|p| {
        let (left, right) = (x(p.start), x(p.end));
        let on = p.start <= now && now < p.end;
        let (channel, show) = (c.item.clone(), p.clone());
        let name = if p.start < from { format!("‹ {}", p.item.name) } else { p.item.name.clone() };
        let wide = right - left;
        let red =
            is_recorded(&p.item).then(|| el().size(8.0, 8.0).radius(4.0).fill(red()).label(tr("Will be recorded")));
        col()
            .key(format!("show-{}", p.item.id))
            .role("button")
            .label(format!("{}, {}, {}", title(&p.item), c.item.name, format::time(p.start)))
            .pin(Some(left), Some(0.0), None, None)
            .size((wide - 4.0).max(3.0), h - 6.0)
            .px(if wide < 40.0 { 2.0 } else { 11.0 })
            .gap(2.0)
            .justify_center()
            .clip_rounded(9.0)
            .fill(if on { t.accent.alpha(0.22) } else { t.text.alpha(0.07) })
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .focus_ring(2.5, -2.0, t.accent)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui, tx: &mut Tx| {
                s.live.showing = Some(Showing { channel: channel.clone(), show: show.clone() });
                tx.focus_when_shown("show-first", tx.focus_visible());
            })
            .child(
                row().gap(6.0).items_center().children(red).child(text(name).font(font::CARD).color(t.text).truncate()),
            )
            .children((wide > 90.0).then(|| {
                text(format!("{} – {}", format::time(p.start), format::time(p.end)))
                    .font(font::META)
                    .color(t.faint)
                    .truncate()
            }))
    });
    let shows: Vec<_> = shows.collect();
    let nothing = shows.is_empty().then(|| {
        row()
            .size(line - 4.0, h - 6.0)
            .px(11.0)
            .items_center()
            .radius(9.0)
            .fill(t.text.alpha(0.03))
            .child(text(tr("No programme")).font(font::META).color(t.faint))
    });
    row()
        .size(side + line, h)
        .child(row().w(side).child(station))
        .child(el().size(line, h - 6.0).children(shows).children(nothing))
}

fn red() -> Color {
    Color::srgb(0xE5484D)
}

/// More about a programme, and what can be done with it.
pub(super) fn dialog(s: &Ui, room: Room, open: &Showing) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(520.0);
    let inner = w - 48.0;
    let Showing { channel, show } = open;
    let item = &show.item;
    let now = format::now();
    let when = format!("{} {} – {}", format::weekday(show.start), format::time(show.start), format::time(show.end));
    let mut buttons = row().gap(10.0).flex_wrap();
    if show.start <= now && now < show.end {
        let id = channel.id.clone();
        buttons = buttons.child(
            button(s, "show-first", Some(&PLAY), tr("Watch"), true)
                .on_press(move |s: &mut Ui, tx: &mut Tx| s.tune(&id, tx)),
        );
    } else {
        buttons = buttons
            .child(button(s, "show-first", None, tr("Close"), true).on_press(|s: &mut Ui| s.live.showing = None));
    }
    let act = |key: &str, label: &str, what: Record| {
        button(s, key, Some(&RECORD), label, false)
            .on_press(move |s: &mut Ui| s.engine.send(Command::Record(what.clone())))
    };
    if show.end > now {
        buttons = buttons.child(match &item.timer_id {
            Some(timer) => act("show-record", tr("Don't record"), Record::Cancel(timer.clone())),
            None => act("show-record", tr("Record"), Record::Once(item.id.clone())),
        });
    }
    if item.is_series == Some(true) || item.series_timer_id.is_some() {
        buttons = buttons.child(match &item.series_timer_id {
            Some(timer) => act("show-series", tr("Don't record the series"), Record::CancelSeries(timer.clone())),
            None => act("show-series", tr("Record the series"), Record::Series(item.id.clone())),
        });
    }
    let overview = item.overview.clone().filter(|o| !o.is_empty());
    let dialog = col()
        .key("show")
        .role("dialog")
        .label(item.name.clone())
        .w(w)
        .padding(24.0)
        .gap(14.0)
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.live.showing = None)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .child(text(item.name.clone()).font(font::PAGE).color(t.text).max_w(inner).wrap())
        .children(item.episode_title.clone().map(|e| text(e).font(font::HEADING).color(t.soft).max_w(inner).wrap()))
        .child(text(format!("{}  ·  {when}", name_of(channel))).font(font::META).color(t.soft).max_w(inner).wrap())
        .children(is_recorded(item).then(|| {
            row()
                .gap(8.0)
                .items_center()
                .child(el().size(9.0, 9.0).radius(4.5).fill(red()))
                .child(text(tr("Will be recorded")).font(font::META).color(t.text))
        }))
        .children(overview.map(|o| {
            col()
                .key("show-about")
                .max_h((room.h - 420.0).max(80.0))
                .scroll(ScrollSpec { stick_bottom: false })
                .child(text(o).font(font::BODY).color(t.soft).max_w(inner).wrap())
        }))
        .child(buttons.mt(4.0));
    el().key("show-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0).alpha(0.55))
        .transition(Transition::opacity())
        .center()
        .child(dialog)
}

pub(super) fn open_dialog(s: &Ui, room: Room) -> Option<El> {
    s.live.showing.as_ref().map(|open| dialog(s, room, open))
}

// ---- Recordings ----

fn recordings(s: &Ui, room: Room, all: &[Item]) -> El {
    let cols = (((room.content() + GAP) / (room.wide() + GAP)) as usize).max(1);
    let w = ((room.content() - GAP * (cols - 1) as f32) / cols as f32).floor();
    let h = w * 9.0 / 16.0;
    row().key("recordings").pl(room.left()).pr(room.gutter).gap(GAP).flex_wrap().children(all.iter().map(|item| {
        let id = item.id.clone();
        Tile::wide(s, item, w)
            .build(s, w, h)
            .key(format!("recording-{id}"))
            .h(h + CAPTION + GAP * 0.5)
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
    }))
}

fn schedule(s: &Ui, room: Room, timers: &[Timer], series: &[Timer]) -> El {
    let t = &s.theme;
    let w = room.content();
    let line = |timer: &Timer, under: String, busy: bool, cancel: Record| {
        row()
            .key(format!("timer-{}", timer.id))
            .w(w)
            .h(64.0)
            .gap(16.0)
            .items_center()
            .child(icon(&RECORD, 22.0).color(if busy { red() } else { t.faint }))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(timer.name.clone()).font(font::CARD).color(t.text).truncate())
                    .child(text(under).font(font::META).color(t.faint).truncate()),
            )
            .child(
                round(
                    s,
                    &format!("cancel-{}", timer.id),
                    &CLOSE,
                    &trf!("Don't record {name}", name = timer.name),
                    false,
                )
                .size(40.0, 40.0)
                .on_press(move |s: &mut Ui| s.engine.send(Command::Record(cancel.clone()))),
            )
    };
    let time = |x: &Option<String>| x.as_deref().and_then(moment);
    let mut timers: Vec<_> = timers.iter().filter(|x| !is_over(x)).collect();
    timers.sort_by_key(|x| time(&x.start_date));
    let single = timers.into_iter().map(|x| {
        let busy = x.status.as_deref() == Some("InProgress");
        let when = time(&x.start_date)
            .zip(time(&x.end_date))
            .map(|(from, to)| format!("{} {} – {}", format::date(from), format::time(from), format::time(to)));
        let state = busy.then(|| tr("Recording now").to_owned());
        let under = [state, when, x.channel_name.clone()].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        line(x, under, busy, Record::Cancel(x.id.clone()))
    });
    let whole = series.iter().map(|x| {
        let channel = x.channel_name.clone().filter(|_| x.record_any_channel != Some(true));
        let under = channel
            .map_or_else(|| tr("Every episode, on any channel").to_owned(), |c| trf!("Every episode on {c}", c = c));
        line(x, under, false, Record::CancelSeries(x.id.clone()))
    });
    let part = |title: &str, lines: Vec<El>| {
        (!lines.is_empty())
            .then(|| col().mb(24.0).child(text(title.to_owned()).font(font::HEADING).color(t.text)).children(lines))
    };
    col()
        .key("schedule")
        .pl(room.left())
        .children(part(tr("Programmes"), single.collect()))
        .children(part(tr("Series"), whole.collect()))
}

/// Servers keep those that are through for a while.
fn is_over(timer: &Timer) -> bool {
    matches!(timer.status.as_deref(), Some("Completed" | "Cancelled" | "Error"))
}

// ---- In the player ----

/// What is on the channel being watched, and how far it is.
pub(super) fn now_playing(s: &Ui, channel: &str, w: f32) -> Option<El> {
    let show = s.on_now(channel)?;
    let part = (format::now() - show.start) as f32 / (show.end - show.start) as f32;
    let white = Color::srgb(0xFFFFFF);
    Some(
        row()
            .key("player-programme")
            .w(w)
            .h(28.0)
            .gap(12.0)
            .items_center()
            .child(text(format::time(show.start)).font(font::TIME).color(white.alpha(0.8)))
            .child(progress_bar(part.clamp(0.0, 1.0), (w - 110.0).max(40.0)))
            .child(text(format::time(show.end)).font(font::TIME).color(white.alpha(0.8))),
    )
}

pub(super) fn title_now(s: &Ui, channel: &str) -> Option<String> {
    s.on_now(channel).map(|x| title(&x.item))
}
