//! Watching together: every device in a group plays the same thing at the same time. What is
//! pressed here goes to the group, and comes back as an order for all, this device included.

use crate::icons::*;
use crate::lang::{tr, trf};
use crate::parts::{Room, button, round};
use crate::queue::{Queue, Repeat};
use crate::state::{Stage, Ui};
use crate::theme::font;
use jellyvision_core::api::{
    Ask, Group, GroupNews, GroupOrder, GroupQueue, GroupState, GroupWhat, Place, Repeating, ticks_to_seconds,
};
use jellyvision_core::{Command, Event, Item, ItemKind, Moment};
use jellyvision_player::Phase;
use rune::{Color, El, ScrollSpec, Transition, Tx, col, el, icon, row, text};
use std::time::Duration;

/// Seconds between two looks at the groups there are, while somebody is looking.
const LOOK: f64 = 2.0;
/// Seconds of stutter that are put up with before the others are asked to wait.
const STALL: f64 = 1.0;
/// Seconds after an order until being off counts: a player needs a moment to get going.
const SETTLE: f64 = 1.5;
/// Seconds of being off that are left alone, that are made up for by playing faster or slower, and
/// that this goes on down to. Beyond the second, only a jump helps.
const OFF: f64 = 0.2;
const FAR: f64 = 2.0;
const ON: f64 = 0.04;
/// Seconds until something the group was asked to play counts as refused; nobody says so.
const REFUSED: f64 = 6.0;

/// The open "Watch together" dialog.
#[derive(Default)]
pub(crate) struct Meeting {
    /// `None` until the server has said.
    groups: Option<Result<Vec<Group>, String>>,
    look: f64,
}

/// The group this device is in.
pub(crate) struct Party {
    id: String,
    pub name: String,
    pub people: Vec<String>,
    pub state: GroupState,
    items: Vec<Item>,
    /// The id of each one's place, by which the group knows it.
    entries: Vec<String>,
    at: usize,
    repeat: Repeating,
    shuffled: bool,
    /// Where the group was at some moment, and whether it has moved on since.
    anchor: (f64, Moment, bool),
    /// Plays along with whatever the group starts. Off once the player was closed here.
    willing: bool,
    /// What plays here is the group's.
    pub shared: bool,
    /// An order whose moment hasn't come.
    pending: Option<GroupOrder>,
    /// Since when the group is owed word that this device is ready.
    owed: Option<f64>,
    /// Since when playback here stands still for want of data, and whether the group knows.
    stalled: Option<(f64, bool)>,
    /// The others were held up by this device, and nothing says yet where they are now.
    lost: bool,
    /// Playing faster or slower to make up for being off.
    speed: f64,
    /// When the last order was carried out.
    settled: f64,
    asked: Option<f64>,
    /// The end was reached, and the group was told.
    over: bool,
}

impl Party {
    fn new(group: Group) -> Self {
        Self {
            id: group.id,
            name: group.name,
            people: group.participants,
            state: group.state,
            items: Vec::new(),
            entries: Vec::new(),
            at: 0,
            repeat: Repeating::None,
            shuffled: false,
            anchor: (0.0, Moment::now(), false),
            willing: true,
            shared: false,
            pending: None,
            owed: None,
            stalled: None,
            lost: false,
            speed: 1.0,
            settled: 0.0,
            asked: None,
            over: false,
        }
    }

    fn entry(&self) -> Option<&String> {
        self.entries.get(self.at)
    }

    /// Where the group is now.
    fn position(&self) -> f64 {
        let (position, moment, moves) = &self.anchor;
        position + if *moves { (-moment.left()).max(0.0) } else { 0.0 }
    }

    fn queue(&self) -> Queue {
        let mut queue = Queue::of_group(self.items.clone(), self.at, self.shuffled);
        queue.repeat = match self.repeat {
            Repeating::None => Repeat::Off,
            Repeating::All => Repeat::All,
            Repeating::One => Repeat::One,
        };
        queue
    }

    /// Something to watch that isn't being watched here.
    fn missed(&self) -> Option<&Item> {
        self.items.get(self.at).filter(|_| !self.shared && self.state != GroupState::Idle)
    }
}

impl Ui {
    /// Whether what plays here is the group's, so that the group has to be asked for changes.
    pub(crate) fn is_shared(&self) -> bool {
        self.party.as_ref().is_some_and(|p| p.shared)
    }

    pub(crate) fn ask(&self, what: Ask) {
        self.engine.send(Command::Together(what));
    }

    /// Asks the group for something that concerns the present entry. Returns whether there is one.
    fn ask_about(&self, what: fn(String) -> Ask) -> bool {
        let entry = self.party.as_ref().filter(|p| p.shared).and_then(|p| p.entry()).cloned();
        entry.map(|e| self.ask(what(e))).is_some()
    }

    pub(crate) fn group_next(&self) -> bool {
        self.ask_about(Ask::Next)
    }

    pub(crate) fn group_previous(&self) -> bool {
        self.ask_about(Ask::Previous)
    }

    /// The place of number `n` of the queue, while that is the group's.
    pub(crate) fn group_entry(&self, n: usize) -> Option<String> {
        self.party.as_ref().filter(|p| p.shared)?.entries.get(n).cloned()
    }

    /// Whether the group has paused, or waits for somebody.
    pub(crate) fn group_rests(&self) -> bool {
        self.party.as_ref().is_some_and(|p| p.shared && !p.anchor.2)
    }

    /// This device could go on, but somebody else is still loading.
    pub(crate) fn waits_for_others(&self) -> bool {
        self.party.as_ref().is_some_and(|p| p.shared && p.state == GroupState::Waiting && p.owed.is_none())
    }

    /// In a group, has everybody play this, and returns true.
    pub(crate) fn share(&mut self, items: &[Item], at: usize, start: f64) -> bool {
        let Some(p) = &mut self.party else { return false };
        if items.iter().any(|i| i.kind == ItemKind::TvChannel) {
            self.say(tr("Live TV can't be watched in a group. Leave the group to watch it.").into());
            return true;
        }
        p.asked = Some(self.clock);
        let back = !std::mem::replace(&mut p.willing, true);
        if back {
            self.ask(Ask::Ignore(false));
        }
        let on = self.config.autoplay_next;
        self.engine.send(Command::PlayTogether { items: items.to_vec(), at, start, on });
        true
    }

    /// Plays what the group plays, from where it is.
    pub(crate) fn play_along(&mut self, tx: &mut Tx) {
        let Some(p) = &mut self.party else { return };
        let Some(item) = p.items.get(p.at).cloned() else { return };
        let start = p.position();
        let back = !std::mem::replace(&mut p.willing, true);
        (p.pending, p.stalled, p.lost, p.over, p.speed) = (None, None, false, false, 1.0);
        (p.asked, p.shared) = (None, true);
        p.owed = Some(self.clock);
        let queue = p.queue();
        if back {
            self.ask(Ask::Ignore(false));
        }
        self.queue = Some(queue);
        self.start(&item, true, tx);
        if let Some(w) = &mut self.watching {
            w.start_at = Some(start);
        }
        self.meeting = None;
    }

    /// Whether this failed while playing along, so that trying again means just that.
    pub(crate) fn retries_along(&self) -> bool {
        let id = self.watching.as_ref().map(|w| &w.id);
        self.party.as_ref().and_then(Party::missed).is_some_and(|i| Some(&i.id) == id)
    }

    /// Something is about to play that was just loaded: it waits for the group.
    pub(crate) fn hold_for_group(&mut self) {
        let clock = self.clock;
        if let Some(p) = self.party.as_mut().filter(|p| p.shared) {
            p.owed = Some(clock);
            self.video.with(|v| v.set_paused(true));
        }
    }

    /// Playback was ended here. The others go on, and needn't wait for this device.
    pub(crate) fn drop_out(&mut self) {
        let Some(p) = self.party.as_mut().filter(|p| p.shared) else { return };
        (p.shared, p.willing) = (false, false);
        (p.pending, p.owed, p.stalled) = (None, None, None);
        self.ask(Ask::Ignore(true));
    }

    /// Out of the group; what plays goes on for this device alone.
    fn part(&mut self) {
        let Some(p) = self.party.take() else { return };
        if p.shared && p.speed != 1.0 {
            self.video.with(|v| v.set_speed(1.0));
        }
    }

    // ---- What the group says ----

    pub(crate) fn on_group(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Groups(found) => {
                if let (Some(p), Ok(all)) = (&mut self.party, &found)
                    && let Some(own) = all.iter().find(|g| g.id == p.id)
                {
                    p.people.clone_from(&own.participants);
                }
                if let Some(m) = &mut self.meeting {
                    m.groups = Some(found);
                }
            }
            Event::GroupLost => {
                if self.party.is_some() {
                    self.part();
                    self.say(tr("The connection broke, and you're out of the group.").into());
                }
            }
            Event::Group(news) => self.on_group_news(news),
            Event::GroupQueue(items, queue) => self.on_group_queue(items, queue, tx),
            Event::GroupOrder(order, at) => self.on_group_order(order, at, tx),
            _ => {}
        }
    }

    fn on_group_news(&mut self, news: GroupNews) {
        match news {
            GroupNews::Joined(group) => {
                self.say(trf!("You're in {group}", group = group.name));
                let ours = std::mem::take(&mut self.founding);
                self.party = Some(Party::new(group));
                // What was already playing is what the group was made for.
                if let Some(w) = self.watching.as_ref().filter(|w| ours && !w.live) {
                    let alone = (vec![w.shown().clone()], 0);
                    let start = w.status.time;
                    let (items, at) = self.queue.as_ref().map_or(alone, |q| (q.items.clone(), q.at));
                    self.share(&items, at, start);
                }
            }
            GroupNews::Left => self.part(),
            GroupNews::NotIn => {
                if self.party.is_some() {
                    self.part();
                    self.say(tr("You aren't in the group any more.").into());
                }
            }
            GroupNews::Gone => {
                self.part();
                self.say(tr("That group has ended.").into());
            }
            GroupNews::Denied => {
                self.part();
                self.say(tr("The group is watching something your account isn't allowed to see.").into());
            }
            GroupNews::Came(name) | GroupNews::Went(name) if self.party.is_none() => drop(name),
            GroupNews::Came(name) => {
                self.say(trf!("{name} joined the group", name = name));
                self.engine.send(Command::Groups);
            }
            GroupNews::Went(name) => {
                self.say(trf!("{name} left the group", name = name));
                self.engine.send(Command::Groups);
            }
            GroupNews::State(state) => {
                let Some(p) = &mut self.party else { return };
                p.state = state;
                if state == GroupState::Playing && p.shared && p.lost {
                    // Being ready is answered with where the group is.
                    p.owed = Some(self.clock);
                }
            }
            // These come as events of their own.
            GroupNews::Queue(_) | GroupNews::Order(_) => {}
        }
    }

    fn on_group_queue(&mut self, items: Vec<Item>, new: GroupQueue, tx: &mut Tx) {
        let Some(p) = &mut self.party else { return };
        p.items = items;
        p.entries = new.entries.into_iter().map(|e| e.0).collect();
        (p.at, p.repeat, p.shuffled) = (new.at, new.repeat, new.shuffled);
        if new.fresh {
            p.anchor = (new.start, Moment::now(), new.playing);
            if p.state == GroupState::Idle {
                p.state = GroupState::Waiting;
            }
        }
        let Some(item) = p.items.get(p.at) else { return };
        if new.fresh && p.willing {
            self.play_along(tx);
        } else if new.fresh {
            let what = trf!("{name} is watching {what}", name = p.name, what = crate::format::title(item));
            self.say(what);
        } else if p.shared {
            self.queue = Some(p.queue());
        }
    }

    fn on_group_order(&mut self, order: GroupOrder, at: Moment, tx: &mut Tx) {
        let clock = self.clock;
        let Some(p) = &mut self.party else { return };
        if order.what == GroupWhat::Stop {
            p.state = GroupState::Idle;
            if std::mem::take(&mut p.shared) {
                (p.pending, p.owed, p.stalled) = (None, None, None);
                self.stop_watching(tx);
            }
            return;
        }
        if p.entry() != Some(&order.entry) {
            return;
        }
        p.anchor = (order.position, at, order.what == GroupWhat::Unpause);
        if !p.shared {
            return;
        }
        p.lost = false;
        if order.what == GroupWhat::Seek {
            p.over = false;
            p.pending = None;
            p.owed = Some(clock);
            let to = order.position;
            if let Some(w) = &mut self.watching {
                w.status.time = to;
            }
            self.video.with(|v| {
                v.set_paused(true);
                v.seek(to, true);
            });
        } else {
            p.pending = Some(order);
        }
        self.show_controls(tx);
    }

    // ---- Keeping up ----

    pub(crate) fn follow_group(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        if let Some(m) = &mut self.meeting {
            if clock >= m.look {
                m.look = clock + LOOK;
                self.engine.send(Command::Groups);
            }
            tx.wake_after(Duration::from_secs_f64((m.look - clock).max(0.1)));
        }
        if self.meeting.is_some() {
            self.met = Some(clock);
        } else if let Some(at) = self.met {
            // The button that opened the dialog has the focus again by then, and would take the
            // space bar, which is for the player.
            if clock - at > 0.03 {
                self.met = None;
                if self.player_in_front() {
                    tx.blur();
                }
            } else {
                tx.wake_after(Duration::from_millis(40));
            }
        }
        let Some(p) = &mut self.party else { return false };
        if let Some(asked) = p.asked {
            if clock - asked > REFUSED {
                p.asked = None;
                self.say(tr("The group didn't start that. Not everybody in it may be allowed to see it.").into());
                return true;
            }
            tx.wake_after(Duration::from_secs_f64(REFUSED));
        }
        let Some(w) = self.watching.as_ref().filter(|_| p.shared) else { return false };
        if w.error.is_some() {
            // Nobody has to wait for a device that can't play it.
            self.drop_out();
            return true;
        }
        let Some(entry) = p.entry().cloned() else { return false };
        let s = &w.status;
        let loaded = w.playback.is_some() && !w.switching && matches!(s.phase, Phase::Playing | Phase::Ended);
        if !loaded {
            return false;
        }
        let time = s.time;
        let place = |time| Place { entry: entry.clone(), time, playing: !s.paused };

        if let Some(since) = p.owed.filter(|_| !s.buffering) {
            // Until a jump is through, the player may still name the old place.
            let near = p.anchor.2 || (time - p.anchor.0).abs() < FAR;
            if near || clock - since > 3.0 {
                p.owed = None;
                // A frame off is what a player can do, and nothing to jump again for.
                let time = if near && !p.anchor.2 { p.anchor.0 } else { time };
                self.engine.send(Command::Together(Ask::Ready(place(time))));
            } else {
                tx.wake_after(Duration::from_millis(100));
            }
        }

        if let Some(order) = &p.pending {
            let left = p.anchor.1.left();
            let go = order.what == GroupWhat::Unpause;
            if left > 0.004 {
                if go && s.paused && (time - order.position).abs() > OFF && p.settled < clock - 1.0 {
                    // Time enough to be at the right place when it starts.
                    p.settled = clock;
                    let to = order.position;
                    self.video.with(|v| v.seek(to, true));
                }
                tx.wake_after(Duration::from_secs_f64(left));
                return false;
            }
            p.pending = None;
            p.settled = clock;
            let to = p.position();
            let off = (time - to).abs() > if go { OFF } else { 0.1 };
            let (level, music) = (p.speed != 1.0, to);
            p.speed = 1.0;
            self.video.with(|v| {
                if level {
                    v.set_speed(1.0);
                }
                if !go {
                    v.set_paused(true);
                }
                if off {
                    v.seek(music, true);
                }
                if go {
                    v.set_paused(false);
                }
            });
            return true;
        }

        match (&mut p.stalled, s.buffering && !s.paused && p.owed.is_none()) {
            (None, true) => {
                p.stalled = Some((clock, false));
                tx.wake_after(Duration::from_secs_f64(STALL));
            }
            (Some((since, told)), true) if !*told => {
                if clock - *since >= STALL {
                    *told = true;
                    p.lost = true;
                    self.engine.send(Command::Together(Ask::Buffering(place(time))));
                } else {
                    tx.wake_after(Duration::from_secs_f64(STALL));
                }
            }
            (Some((_, told)), false) => {
                if *told {
                    self.engine.send(Command::Together(Ask::Ready(place(time))));
                }
                p.stalled = None;
                p.settled = clock;
            }
            _ => {}
        }

        let steady = p.anchor.2 && !p.lost && !s.paused && !s.buffering && s.phase == Phase::Playing;
        if steady && p.owed.is_none() && clock - p.settled > SETTLE {
            let off = p.position() - time;
            let speed = if off.abs() > FAR {
                let to = p.position() + 0.1;
                if to < w.duration() - 1.0 {
                    p.settled = clock;
                    self.video.with(|v| v.seek(to, true));
                }
                1.0
            } else if off.abs() > if p.speed == 1.0 { OFF } else { ON } {
                1.0 + off.clamp(-0.25, 0.25)
            } else {
                1.0
            };
            // Not for every small change of a change.
            if (speed - p.speed).abs() > 0.03 || speed == 1.0 && p.speed != 1.0 {
                p.speed = speed;
                self.video.with(|v| v.set_speed(speed));
            }
        }
        false
    }

    /// The end was reached: the group goes on to the next, or is through.
    pub(crate) fn group_ended(&mut self) {
        let after = self.queue.as_ref().is_some_and(|q| q.repeat != Repeat::Off || q.after().is_some());
        let Some(p) = &mut self.party else { return };
        if !std::mem::replace(&mut p.over, true) && !(after && self.group_next()) {
            self.ask(Ask::Stop);
        }
    }

    pub(crate) fn meet(&mut self, tx: &mut Tx) {
        self.meeting = Some(Meeting::default());
        tx.focus_when_shown("together-close", false);
    }

    #[cfg(test)]
    pub(crate) fn meet_for_test(&mut self) {
        self.meeting = Some(Meeting::default());
    }

    fn found_group(&mut self) {
        let name = self.account.as_ref().map(|a| a.user_name.as_str()).unwrap_or_default();
        self.founding = true;
        self.ask(Ask::New(trf!("{name}'s group", name = name)));
    }
}

/// Seconds from which an item goes on for this user.
pub(crate) fn resume(item: &Item, from_start: bool) -> f64 {
    if from_start { 0.0 } else { ticks_to_seconds(item.user_data.playback_position_ticks) }
}

/// Leads back to the group from any page.
pub(crate) fn chip(s: &Ui, room: Room) -> Option<El> {
    let t = &s.theme;
    let p = s.party.as_ref().filter(|_| s.stage == Stage::Browsing)?;
    // In a narrow window the top belongs to the page, as far as the edge.
    let (top, bottom) = if room.narrow() { (None, Some(room.bar + 84.0)) } else { (Some(24.0), None) };
    Some(
        row()
            .key("together-chip")
            .role("button")
            .label(trf!("In {group}, {n} there", group = p.name, n = p.people.len()))
            .pin(None, top, Some(room.gutter), bottom)
            .h(40.0)
            .px(14.0)
            .gap(9.0)
            .items_center()
            .radius(20.0)
            .fill(t.raised)
            .border(1.0, t.line)
            .hover(t.text.alpha(0.08))
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .on_press(|s: &mut Ui, tx: &mut Tx| s.meet(tx))
            .child(icon(&TOGETHER, 19.0).color(t.accent))
            .child(text(p.people.len().to_string()).font(font::BUTTON).color(t.text)),
    )
}

pub(crate) fn dialog(s: &Ui, room: Room, m: &Meeting) -> El {
    let t = &s.theme;
    let w = (room.w - 40.0).min(520.0);
    let inner = w - 48.0;
    let line = |what: String| text(what).font(font::BODY).color(t.soft).max_w(inner).wrap();
    let (title, body) = match &s.party {
        Some(p) => (p.name.clone(), inside(s, p, inner)),
        None => {
            let known = match &m.groups {
                None => line(tr("Looking for groups.").into()),
                Some(Err(why)) => line(why.clone()),
                Some(Ok(all)) => col()
                    .max_h((room.h - 360.0).max(120.0))
                    .gap(10.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .children(all.iter().map(|g| open(s, g, inner))),
            };
            let start = button(s, "together-new", Some(&TOGETHER), tr("Start a group"), true)
                .on_press(|s: &mut Ui| s.found_group());
            let about = tr("In a group, everybody sees the same thing at the same moment. Whatever one of you plays, \
                         pauses or skips, all do.");
            let known = known.key("together-known");
            let may = !matches!(m.groups, Some(Err(_)));
            let body = col().key("together-outside").gap(16.0).child(line(about.into())).child(known);
            (tr("Watch together").to_owned(), body.children(may.then(|| row().key("together-start").child(start))))
        }
    };
    let dialog = col()
        .key("together")
        .role("dialog")
        .label(tr("Watch together"))
        .w(w)
        .padding(24.0)
        .gap(16.0)
        .radius(20.0)
        .fill(t.raised)
        .border(1.0, t.line)
        .shadow(12.0, 40.0, Color::srgb(0).alpha(0.5))
        .modal(true, |s: &mut Ui| s.meeting = None)
        .directional_focus()
        .on_button(crate::parts::side_closes)
        .child(
            row()
                .w(inner)
                .justify_between()
                .items_center()
                .child(text(title).font(font::HEADING).color(t.text).max_w(inner - 60.0).truncate())
                .child(
                    round(s, "together-close", &CLOSE, tr("Close"), false)
                        .size(38.0, 38.0)
                        .on_press(|s: &mut Ui| s.meeting = None),
                ),
        )
        .child(body);
    el().key("together-back")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(room.w, room.h)
        .fill(Color::srgb(0).alpha(0.55))
        .transition(Transition::opacity())
        .center()
        .child(dialog)
}

fn doing(state: GroupState) -> &'static str {
    match state {
        GroupState::Idle => tr("Nothing playing"),
        GroupState::Waiting => tr("Loading"),
        GroupState::Paused => tr("Paused"),
        GroupState::Playing => tr("Playing"),
    }
}

fn open(s: &Ui, g: &Group, w: f32) -> El {
    let t = &s.theme;
    let id = g.id.clone();
    let who = format!("{}  ·  {}", g.participants.join(", "), doing(g.state));
    row()
        .w(w)
        .padding(14.0)
        .gap(14.0)
        .items_center()
        .radius(14.0)
        .fill(t.text.alpha(0.05))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(g.name.clone()).font(font::CARD).color(t.text).truncate())
                .child(text(who).font(font::META).color(t.faint).truncate()),
        )
        .child(
            button(s, &format!("together-join-{id}"), None, tr("Join"), false)
                .on_press(move |s: &mut Ui| s.ask(Ask::Join(id.clone()))),
        )
}

/// The group one is in: who is there, what it plays.
fn inside(s: &Ui, p: &Party, w: f32) -> El {
    let t = &s.theme;
    let now = match p.items.get(p.at).filter(|_| p.state != GroupState::Idle) {
        Some(item) => format!("{}: {}", doing(p.state), crate::format::title(item)),
        None => tr("Nothing playing yet. Play something, and it plays for everybody.").into(),
    };
    let people = p.people.iter().map(|name| {
        row()
            .h(36.0)
            .px(12.0)
            .gap(8.0)
            .items_center()
            .radius(18.0)
            .fill(t.text.alpha(0.07))
            .child(icon(&PERSON, 17.0).color(t.soft))
            .child(text(name.clone()).font(font::META).color(t.text).max_w(w - 60.0).truncate())
    });
    let along = p.missed().map(|_| {
        button(s, "together-along", Some(&PLAY), tr("Watch along"), true)
            .on_press(|s: &mut Ui, tx: &mut Tx| s.play_along(tx))
    });
    let leave =
        button(s, "together-leave", None, tr("Leave the group"), false).on_press(|s: &mut Ui| s.ask(Ask::Leave));
    col()
        .key("together-inside")
        .gap(16.0)
        .child(text(now).font(font::BODY).color(t.soft).max_w(w).wrap())
        .child(row().w(w).gap(8.0).flex_wrap().children(people))
        .child(row().w(w).gap(10.0).flex_wrap().children(along).child(leave))
}
