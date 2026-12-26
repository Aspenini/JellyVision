//! What happens around a playing video: starting, reporting, skipping, going on to the next.

use crate::lang::{tr, trf};
use crate::pages::{PICTURES, SPEEDS};
use crate::queue::Repeat;
use crate::state::Ui;
use jellyvision_core::api::{Ask, Repeating};
use jellyvision_core::{Command, Item, ItemKind, Offer, Playback, Tick, TickKind, Want};
use jellyvision_player::{Media, Phase, Status, SubtitleFile, Track, TrackKind};
use rune::{Key, KeyEvent, MediaKey, Tx};
use std::sync::Arc;
use std::time::Duration;

/// Seconds the controls stay after the last sign of the user.
const CONTROLS: f64 = 3.2;
/// Seconds between progress reports.
const REPORT: f64 = 10.0;
/// Seconds until a change of volume and such is worth a report of its own.
const SETTLED: f64 = 1.0;
/// Seconds before the end from which the next episode is offered, when the credits aren't marked.
const NEAR_END: f64 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Audio,
    Subtitles,
    Speed,
    Chapters,
    Queue,
    /// How the picture fits, which version it is, and what the player knows about it.
    More,
}

/// A sound track or subtitles to pick from, whoever has them.
#[derive(Clone)]
pub(crate) struct Choice {
    pub label: String,
    pub selected: bool,
    pub pick: Pick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Subtitles turned off.
    None,
    /// The player has it, by its own number.
    Player(i64),
    /// The server has to send another video, with this stream of the original in it.
    Server(i32),
}

/// What other devices show about playback here, besides the time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Told {
    paused: bool,
    muted: bool,
    volume: i32,
    audio: Option<i32>,
    subtitle: Option<i32>,
    repeat: Repeating,
    shuffled: bool,
}

/// A line of a song, and the second it is sung at if that is known.
pub(crate) type Words = Vec<(Option<f64>, String)>;

pub(crate) struct Watching {
    pub id: String,
    /// Plays below the pages instead of over them.
    pub music: bool,
    /// A channel: nothing to seek in, and no end.
    pub live: bool,
    /// As the page had it that playback started on.
    item: Item,
    pub lyrics: Words,
    /// Known from the page playback started on, before the server has answered.
    pub title: String,
    pub playback: Option<Arc<Playback>>,
    pub status: Status,
    /// Set while the scrub bar is held.
    pub scrub: Option<f64>,
    /// The moment under the pointer while it is over the scrub bar.
    pub hover: Option<f64>,
    pub menu: Option<Menu>,
    pub error: Option<String>,
    pub controls: bool,
    controls_until: f64,
    reported: Option<f64>,
    told: Told,
    /// The version that plays or is to play. None until somebody has decided.
    pub source: Option<String>,
    /// Where another device wants it to start.
    pub start_at: Option<f64>,
    skipped_intro: bool,
    /// The original wouldn't play, so the server is converting it.
    pub converting: bool,
    /// Another version of the video is on its way, and takes over from this one where it is then.
    pub switching: bool,
    /// Seconds the subtitles come after the sound. Only for this video: its file is what is off.
    pub subtitle_delay: f64,
    /// Paused by us, not by the user, until the screen has switched and shows something again.
    held: bool,
}

impl Watching {
    fn new(item: &Item, clock: f64) -> Self {
        Self {
            id: item.id.clone(),
            title: crate::format::title(item).to_owned(),
            music: item.kind.is_sound(),
            live: item.kind == ItemKind::TvChannel,
            item: item.clone(),
            lyrics: Vec::new(),
            playback: None,
            status: Status { phase: Phase::Loading, ..Status::default() },
            scrub: None,
            hover: None,
            menu: None,
            error: None,
            controls: true,
            controls_until: clock + CONTROLS,
            reported: None,
            told: Told::default(),
            source: None,
            start_at: None,
            skipped_intro: false,
            converting: false,
            switching: false,
            subtitle_delay: 0.0,
            held: false,
        }
    }

    /// What is playing, as well as it is known by now.
    pub fn shown(&self) -> &Item {
        self.playback.as_ref().map_or(&self.item, |p| &p.item)
    }

    /// The line being sung.
    pub fn line_now(&self) -> Option<usize> {
        self.lyrics.iter().rposition(|(at, _)| at.is_some_and(|at| at <= self.status.time + 0.15))
    }

    /// What there is to pick from. Off isn't in it.
    pub fn choices(&self, kind: TrackKind) -> Vec<Choice> {
        let offer = |o: &Offer| Choice { label: o.title.clone(), selected: o.selected, pick: Pick::Server(o.stream) };
        let playback = self.playback.as_deref();
        // A converted video has the one sound track it was made with; the server has the others.
        if let Some(p) = playback.filter(|p| kind == TrackKind::Audio && !p.audio.is_empty()) {
            return p.audio.iter().map(offer).collect();
        }
        let own = self.status.tracks.iter().filter(|t| t.kind == kind);
        // The player numbers files in an order of its own; the server's is the one people know.
        let place = |t: &&Track| playback?.subtitles.iter().position(|s| Some(&s.url) == t.file.as_ref());
        let mut own: Vec<_> = own.collect();
        own.sort_by_key(place);
        let own =
            own.into_iter().map(|t| Choice { label: t.label.clone(), selected: t.selected, pick: Pick::Player(t.id) });
        let drawn = playback.filter(|_| kind == TrackKind::Subtitle).into_iter().flat_map(|p| &p.drawn);
        own.chain(drawn.map(offer)).collect()
    }

    /// The stream of the original that one of the player's subtitles was made from.
    fn stream_of(&self, track: i64) -> Option<i32> {
        let track = self.status.tracks.iter().find(|t| t.kind == TrackKind::Subtitle && t.id == track)?;
        let file = track.file.as_deref()?;
        self.playback.as_ref()?.subtitles.iter().find(|s| s.url == file).map(|s| s.stream)
    }

    /// Which stream of the original each of the choices is. The player numbers those inside a file
    /// by kind, in the order they are in.
    fn numbered(&self, kind: TrackKind) -> Vec<(i32, Choice)> {
        let name = if kind == TrackKind::Audio { "Audio" } else { "Subtitle" };
        let Some(p) = &self.playback else { return Vec::new() };
        let source = p.item.media_sources.iter().find(|s| s.id == p.source).or(p.item.media_sources.first());
        let inside: Vec<i32> = source
            .into_iter()
            .flat_map(|s| &s.media_streams)
            .filter(|s| s.kind == name && !s.is_external)
            .map(|s| s.index)
            .collect();
        let own = |track: i64| self.status.tracks.iter().any(|t| t.kind == kind && t.id == track && t.file.is_none());
        let mut nth = 0;
        let mut out = Vec::new();
        for c in self.choices(kind) {
            let stream = match c.pick {
                Pick::Server(stream) => Some(stream),
                Pick::Player(track) if own(track) => {
                    nth += 1;
                    inside.get(nth - 1).copied()
                }
                Pick::Player(track) => self.stream_of(track),
                Pick::None => None,
            };
            out.extend(stream.map(|s| (s, c)));
        }
        out
    }

    fn chosen(&self, kind: TrackKind) -> Option<i32> {
        self.numbered(kind).into_iter().find(|(_, c)| c.selected).map(|(n, _)| n)
    }

    /// The sound and subtitles of a converted video as they are now, by their streams.
    fn streams(&self) -> (Option<i32>, Option<Option<i32>>) {
        let selected = |kind| self.choices(kind).into_iter().find(|c| c.selected).map(|c| c.pick);
        let stream = |pick| match pick {
            Pick::Server(stream) => Some(stream),
            Pick::Player(track) => self.stream_of(track),
            Pick::None => None,
        };
        if self.playback.as_ref().is_none_or(|p| p.audio.is_empty()) {
            return (None, None);
        }
        (selected(TrackKind::Audio).and_then(stream), Some(selected(TrackKind::Subtitle).and_then(stream)))
    }

    pub fn duration(&self) -> f64 {
        if self.live {
            return 0.0;
        }
        let known = self.playback.as_ref().and_then(|p| p.item.runtime_seconds()).unwrap_or(0.0);
        if self.status.duration > 0.0 { self.status.duration } else { known }
    }

    pub fn time(&self) -> f64 {
        self.scrub.unwrap_or(self.status.time)
    }

    fn segment(&self, kind: &str) -> Option<(f64, f64)> {
        let seconds = |ticks| jellyvision_core::api::ticks_to_seconds(ticks);
        let segments = &self.playback.as_ref()?.segments;
        segments
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| (seconds(s.start_ticks), seconds(s.end_ticks)))
            .find(|(start, end)| self.status.time >= *start && self.status.time < end - 1.0)
    }

    /// Where skipping the intro leads, while there is one to skip.
    pub fn intro_end(&self) -> Option<f64> {
        self.segment("Intro").map(|(_, end)| end)
    }

    pub fn is_nearly_over(&self) -> bool {
        let left = self.duration() - self.status.time;
        !self.live && self.status.phase == Phase::Ended
            || self.segment("Outro").is_some()
            || self.duration() > NEAR_END * 4.0 && left < NEAR_END
    }

    /// Where each chapter starts, with its name. A single one says nothing.
    pub fn chapters(&self) -> Vec<(f64, String)> {
        let all = self.playback.as_ref().map_or(&[][..], |p| &p.item.chapters);
        let named = all.iter().enumerate().filter(|_| all.len() > 1).map(|(n, c)| {
            let name =
                c.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| trf!("Chapter {n}", n = n + 1));
            (jellyvision_core::api::ticks_to_seconds(c.start_position_ticks), name)
        });
        named.collect()
    }

    pub fn is_waiting(&self) -> bool {
        self.error.is_none() && (self.switching || self.status.phase == Phase::Loading || self.status.buffering)
    }
}

impl Ui {
    pub(crate) fn play(&mut self, item: &Item, from_start: bool, tx: &mut Tx) {
        if self.share(std::slice::from_ref(item), 0, crate::together::resume(item, from_start)) {
            return;
        }
        self.queue = None;
        self.start(item, from_start, tx);
    }

    /// Plays an item without touching the queue it may be from.
    pub(crate) fn start(&mut self, item: &Item, from_start: bool, tx: &mut Tx) {
        self.report_stop();
        let mut watching = Watching::new(item, self.clock);
        watching.source = self.versions.get(&item.id).cloned();
        let music = watching.music;
        self.listening &= music;
        self.watching = Some(watching);
        self.ask_to_play(item.id.clone(), from_start, false, (None, None));
        // Nobody has to look at music, nor lose their place in a page over it.
        tx.set_keep_awake(!music);
        if !music {
            tx.blur();
        }
    }

    /// Whether the player has the window to itself, and with it the keys.
    pub(crate) fn player_in_front(&self) -> bool {
        self.watching.as_ref().is_some_and(|w| !w.music || self.listening)
    }

    fn ask_to_play(
        &self,
        item: String,
        from_start: bool,
        transcode: bool,
        (audio, subtitle): (Option<i32>, Option<Option<i32>>),
    ) {
        let want = Want {
            audio_languages: languages(&self.config.audio_language),
            subtitle_languages: languages(&self.config.subtitle_language),
            show_subtitles: self.config.show_subtitles,
            audio,
            subtitle,
            source: self.watching.as_ref().and_then(|w| w.source.clone()),
        };
        self.engine.send(Command::Play { item, quality: self.config.quality, from_start, transcode, want });
    }

    pub(crate) fn pick(&mut self, kind: TrackKind, pick: Pick) {
        let Some(w) = &mut self.watching else { return };
        w.menu = None;
        if w.switching || w.choices(kind).iter().any(|c| c.selected && c.pick == pick) {
            return;
        }
        let stream = match pick {
            Pick::Server(stream) => Some(stream),
            Pick::Player(track) => w.stream_of(track),
            Pick::None => None,
        };
        // Subtitles drawn into the picture only leave it with another video.
        let drawn = kind == TrackKind::Subtitle && w.playback.iter().any(|p| p.drawn.iter().any(|d| d.selected));
        if matches!(pick, Pick::Server(_)) || drawn {
            let (audio, subtitle) = w.streams();
            let streams = match kind {
                TrackKind::Audio => (stream, subtitle),
                TrackKind::Subtitle => (audio, Some(stream)),
            };
            w.switching = true;
            let id = w.id.clone();
            self.ask_to_play(id, false, true, streams);
        } else {
            let track = if let Pick::Player(track) = pick { Some(track) } else { None };
            self.video.with(|p| p.select(kind, track));
        }
    }

    /// Goes on with another version of the same title, from the same place.
    pub(crate) fn pick_version(&mut self, source: String) {
        let Some(w) = &mut self.watching else { return };
        w.menu = None;
        if w.switching || w.playback.as_ref().is_some_and(|p| p.source == source) {
            return;
        }
        w.switching = true;
        // Whatever ailed the one before.
        w.converting = false;
        w.source = Some(source.clone());
        let id = w.id.clone();
        self.versions.insert(id.clone(), source);
        self.ask_to_play(id, false, false, (None, None));
    }

    /// The next way to fit the picture to the screen.
    fn cycle_picture(&mut self, tx: &mut Tx) {
        let now = PICTURES.iter().position(|p| p.0 == self.config.picture).unwrap_or(0);
        let (picture, name) = PICTURES[(now + 1) % PICTURES.len()];
        self.configure(|c| c.picture = picture);
        self.say(trf!("Picture: {how}", how = tr(name)));
        self.show_controls(tx);
    }

    /// The same by the number a stream has in the original. Without one, subtitles are off.
    pub(crate) fn pick_stream(&mut self, kind: TrackKind, stream: Option<i32>) {
        let Some(w) = &self.watching else { return };
        match stream {
            None => self.pick(kind, Pick::None),
            Some(stream) => {
                let found = w.numbered(kind).into_iter().find(|(n, _)| *n == stream);
                if let Some((_, choice)) = found {
                    self.pick(kind, choice.pick);
                }
            }
        }
    }

    pub(crate) fn on_playable(&mut self, playback: Arc<Playback>) -> bool {
        // Closed again, or something else was started, while the server was thinking.
        let Some(w) = self.watching.as_mut().filter(|w| w.id == playback.item.id) else {
            self.engine.send(Command::Replaced(playback));
            return false;
        };
        let switched = std::mem::take(&mut w.switching);
        // Whatever is asked for from here on is about this one.
        w.source = Some(playback.source.clone());
        // A retry carries on from where the first attempt broke off, and so does another version.
        let start = if switched || w.converting && w.status.time > 0.0 {
            w.status.time
        } else {
            w.start_at.unwrap_or(playback.start)
        };
        self.video.load(Media {
            url: playback.url.clone(),
            start,
            subtitles: playback
                .subtitles
                .iter()
                .cloned()
                .map(|s| SubtitleFile { url: s.url, title: s.title, language: s.language, selected: s.selected })
                .collect(),
            audio_languages: languages(&self.config.audio_language),
            subtitle_languages: languages(&self.config.subtitle_language),
            show_subtitles: self.config.show_subtitles,
            subtitle_delay: w.subtitle_delay,
        });
        if w.music && playback.item.has_lyrics != Some(false) {
            self.engine.send(Command::Lyrics(w.id.clone()));
        }
        let (paused, speed) = (w.status.paused, w.status.speed);
        let old = w.playback.replace(playback);
        if let Some(old) = old.filter(|_| switched) {
            // To the user, and to the server, this is still the same sitting.
            self.video.with(|p| {
                p.set_speed(speed);
                p.set_paused(paused);
            });
            self.engine.send(Command::Replaced(old));
        } else {
            w.reported = None;
            self.hold_for_group();
        }
        true
    }

    pub(crate) fn on_play_failed(&mut self, why: String) {
        let Some(w) = &mut self.watching else { return };
        if std::mem::take(&mut w.switching) {
            // What was playing still is.
            w.source = w.playback.as_ref().map(|p| p.source.clone());
            self.say(why);
        } else {
            w.error = Some(why);
        }
    }

    /// Takes in what the player says. Returns whether anything visible changed.
    pub(crate) fn fit_screen(&mut self) {
        let status = self.watching.as_ref().filter(|_| self.full.get()).map(|w| &w.status);
        let fits = match status.filter(|_| self.config.match_refresh_rate) {
            None => None,
            Some(s) if s.fps > 0.0 && s.phase == Phase::Playing => Some(s.fps),
            // Between two videos: the next one mostly wants the same.
            Some(_) => self.fitted,
        };
        self.fitted = fits;
        let dark = self.video.fit_screen(fits);
        if let Some(w) = &mut self.watching
            && w.held != dark
            && (w.held || !w.status.paused && w.status.phase == Phase::Playing)
        {
            w.held = dark;
            let rests = self.group_rests();
            self.video.with(|p| p.set_paused(dark || rests));
        }
    }

    pub(crate) fn follow_playback(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let status = self.video.status();
        // Skipping intros by itself, every device would have the whole group jump.
        let shared = self.is_shared();
        let Some(w) = &mut self.watching else { return false };
        let mut changed = false;
        match status {
            Err(why) if w.error.is_none() => {
                w.error = Some(why);
                changed = true;
            }
            // Until this video was handed over, the player still talks about the one before.
            Ok(Some(status)) if w.playback.is_some() && w.status != status => {
                // A page needn't be drawn again for every step of a song's clock.
                let steps = if self.listening { 10.0 } else { 1.0 };
                let step = |s: &Status| (s.time * steps) as i64;
                let same = Status { time: status.time, buffered: status.buffered, ..w.status.clone() } == status;
                let line = w.line_now();
                changed = !w.music || !same || step(&w.status) != step(&status);
                w.status = status;
                if self.listening
                    && w.line_now() != line
                    && let Some(n) = w.line_now()
                {
                    tx.scroll_center_in("lyrics", format!("lyric-{n}"));
                }
            }
            _ => {}
        }

        if w.controls && !w.music {
            let hold = w.status.paused || w.menu.is_some() || w.scrub.is_some() || w.is_waiting() || w.error.is_some();
            if hold {
                w.controls_until = clock + CONTROLS;
            } else if clock >= w.controls_until {
                w.controls = false;
                changed = true;
                tx.set_cursor(Some(rune::Cursor::Hidden));
                if tx.focused().is_some() {
                    tx.blur();
                }
            } else {
                tx.wake_after(Duration::from_secs_f64(w.controls_until - clock));
            }
        }

        match w.status.phase.clone() {
            Phase::Playing => {
                let time = w.status.time;
                let told = Told {
                    paused: w.status.paused,
                    muted: w.status.muted,
                    volume: self.config.volume.round() as i32,
                    audio: w.chosen(TrackKind::Audio),
                    subtitle: w.chosen(TrackKind::Subtitle),
                    repeat: self.queue.as_ref().map_or(Repeating::None, |q| q.repeat.for_server()),
                    shuffled: self.queue.as_ref().is_some_and(|q| q.is_shuffled()),
                };
                // A dragged slider would tell the server about every step.
                let news = told.paused != w.told.paused
                    || told != w.told && w.reported.is_some_and(|at| clock - at >= SETTLED);
                if told != w.told && !news {
                    tx.wake_after(Duration::from_secs_f64(SETTLED));
                }
                if let Some(end) = w.intro_end().filter(|_| self.config.skip_intros && !shared && !w.skipped_intro) {
                    w.skipped_intro = true;
                    self.video.with(|p| p.seek(end, true));
                }
                let kind = match w.reported {
                    None => Some(TickKind::Start),
                    Some(at) if clock - at >= REPORT || news => Some(TickKind::Progress),
                    Some(_) => None,
                };
                if let Some(kind) = kind.filter(|_| time > 0.0 || w.reported.is_none()) {
                    w.reported = Some(clock);
                    w.told = told;
                    self.report(kind);
                }
            }
            Phase::Ended if shared => self.group_ended(),
            Phase::Ended if w.live => {
                if w.error.is_none() {
                    w.error = Some(tr("The channel has stopped.").into());
                    changed = true;
                }
            }
            Phase::Ended if w.reported.is_some() => {
                let queued = self.queue.as_ref();
                if let Some(q) = queued.filter(|q| q.repeat == Repeat::One) {
                    self.jump_to(q.at, true, tx);
                } else if self.next_item().is_none() {
                    self.stop_watching(tx);
                } else if queued.is_some() || self.config.autoplay_next {
                    self.play_next(tx);
                } else {
                    self.report_stop();
                    self.show_controls(tx);
                }
                changed = true;
            }
            Phase::Failed(why) if w.error.is_none() => {
                changed = true;
                // Anything the player can't handle, the server can still turn into something simpler.
                if w.converting {
                    w.error = Some(why);
                } else {
                    let streams = w.streams();
                    w.converting = true;
                    w.switching = false;
                    w.status.phase = Phase::Loading;
                    if let Some(old) = w.playback.take() {
                        self.engine.send(Command::Replaced(old));
                    }
                    let id = w.id.clone();
                    self.ask_to_play(id, false, true, streams);
                }
            }
            _ => {}
        }
        changed
    }

    fn report(&self, kind: TickKind) {
        let Some(w) = &self.watching else { return };
        let Some(playback) = w.playback.clone() else { return };
        let Told { audio, subtitle, repeat, shuffled, .. } = w.told;
        self.engine.send(Command::Report(Tick {
            playback,
            kind,
            time: w.status.time,
            paused: w.status.paused,
            muted: w.status.muted,
            volume: self.config.volume,
            audio,
            subtitle,
            repeat,
            shuffled,
        }));
    }

    pub(crate) fn report_stop(&mut self) {
        if self.watching.as_mut().and_then(|w| w.reported.take()).is_some() {
            self.report(TickKind::Stop);
        } else if let Some(unseen) = self.watching.as_mut().filter(|w| w.live).and_then(|w| w.playback.take()) {
            // Never got as far as a report, but the server has tuned in.
            self.engine.send(Command::Replaced(unseen));
        }
    }

    pub(crate) fn stop_watching(&mut self, tx: &mut Tx) {
        if self.watching.is_none() {
            return;
        }
        self.report_stop();
        self.drop_out();
        let old = self.watching.take();
        let music = old.as_ref().is_some_and(|w| w.music);
        let back = old.filter(|w| w.live).map_or_else(|| "play".to_owned(), |w| format!("channel-{}", w.id));
        self.queue = None;
        self.listening = false;
        self.video.stop();
        tx.set_keep_awake(false);
        if music {
            // The page has been there all along.
            return self.configure(|_| {});
        }
        tx.set_cursor(None);
        tx.set_full_screen(false);
        // The volume moved in many small steps; it is only written down now.
        self.configure(|_| {});
        // Continue Watching and the page behind may have changed.
        self.load_page();
        tx.focus_when_shown(back, false);
    }

    /// The pointer went along the scrub bar, or left it.
    pub(crate) fn hover(&mut self, at: Option<f64>, tx: &mut Tx) {
        let shown = self.keep_controls(tx);
        let same = self.watching.as_mut().is_none_or(|w| std::mem::replace(&mut w.hover, at) == at);
        if shown && same {
            tx.live_only();
        }
    }

    pub(crate) fn show_controls(&mut self, tx: &mut Tx) {
        if self.keep_controls(tx) {
            tx.live_only();
        }
    }

    /// Whether they were there already, so that nothing visible changed.
    fn keep_controls(&mut self, tx: &mut Tx) -> bool {
        let until = self.clock + CONTROLS;
        let Some(w) = &mut self.watching else { return false };
        w.controls_until = until;
        let shown = std::mem::replace(&mut w.controls, true);
        if !shown {
            tx.set_cursor(None);
        }
        tx.wake_after(Duration::from_secs_f64(CONTROLS));
        shown
    }

    pub(crate) fn toggle_pause(&mut self, tx: &mut Tx) {
        let paused = self.watching.as_ref().is_some_and(|w| w.status.paused);
        self.set_paused(!paused, tx);
    }

    pub(crate) fn set_paused(&mut self, paused: bool, tx: &mut Tx) {
        let Some(w) = &self.watching else { return };
        if self.is_shared() {
            self.ask(if paused { Ask::Pause } else { Ask::Unpause });
        } else if w.status.phase == Phase::Ended {
            self.video.with(|p| {
                p.seek(0.0, true);
                p.set_paused(false);
            });
        } else {
            self.video.with(|p| p.set_paused(paused));
        }
        self.show_controls(tx);
    }

    pub(crate) fn skip(&mut self, seconds: f64, tx: &mut Tx) {
        let Some(w) = self.watching.as_ref().filter(|w| !w.live) else { return self.show_controls(tx) };
        let to = (w.status.time + seconds).clamp(0.0, (w.duration() - 1.0).max(0.0));
        self.seek(to, true);
        self.show_controls(tx);
    }

    /// One chapter on or back. Back leads to the start of this one first, unless that was just now.
    fn skip_chapter(&mut self, on: bool, tx: &mut Tx) -> bool {
        let Some(w) = &self.watching else { return false };
        let (now, chapters) = (w.status.time, w.chapters());
        let to = if on {
            chapters.iter().find(|c| c.0 > now + 0.5)
        } else {
            chapters.iter().rev().find(|c| c.0 < now - 3.0).or(chapters.first())
        };
        let Some((at, name)) = to.cloned() else { return !chapters.is_empty() };
        self.seek(at, true);
        self.say(name);
        self.show_controls(tx);
        true
    }

    pub(crate) fn seek(&mut self, to: f64, exact: bool) {
        if self.watching.as_ref().is_some_and(|w| w.live) {
            return;
        }
        if self.is_shared() {
            // The others needn't follow a hand along the bar.
            if exact {
                self.ask(Ask::Seek(to));
            }
            return;
        }
        self.video.with(|p| p.seek(to, exact));
    }

    pub(crate) fn set_volume(&mut self, percent: f64, tx: &mut Tx) {
        let percent = percent.clamp(0.0, 100.0);
        self.video.with(|p| {
            p.set_muted(false);
            p.set_volume(percent);
        });
        self.config.volume = percent;
        self.show_controls(tx);
    }

    pub(crate) fn delay_audio(&mut self, by: f64) {
        // Whole hundredths, or steps there and back wouldn't meet at nothing.
        let to = ((self.config.audio_delay + by) * 100.0).round() / 100.0;
        self.configure(|c| c.audio_delay = to.clamp(-5.0, 5.0));
    }

    pub(crate) fn delay_subtitles(&mut self, by: f64) {
        let Some(w) = &mut self.watching else { return };
        w.subtitle_delay = ((w.subtitle_delay + by) * 100.0).round() / 100.0;
        let to = w.subtitle_delay;
        self.video.with(|p| p.set_subtitle_delay(to));
    }

    pub(crate) fn toggle_mute(&mut self, tx: &mut Tx) {
        let muted = self.watching.as_ref().is_some_and(|w| w.status.muted);
        self.video.with(|p| p.set_muted(!muted));
        self.show_controls(tx);
    }

    /// Picks the track after the current one; subtitles pass through "off".
    fn cycle(&mut self, kind: TrackKind, tx: &mut Tx) {
        let Some(w) = self.watching.as_ref().filter(|w| !w.switching) else { return };
        let all = w.choices(kind);
        let next = match all.iter().position(|c| c.selected) {
            Some(n) if n + 1 < all.len() => Some(&all[n + 1]),
            Some(_) if kind == TrackKind::Subtitle => None,
            _ => all.first(),
        };
        let off = || (Pick::None, tr("Subtitles off").into());
        let (pick, name) = match next {
            Some(c) => (c.pick, c.label.clone()),
            None if kind == TrackKind::Subtitle => off(),
            None => return,
        };
        self.pick(kind, pick);
        self.say(name);
        self.show_controls(tx);
    }

    /// One step faster or slower. A group has the one speed, and a channel its own.
    fn change_speed(&mut self, by: isize, tx: &mut Tx) {
        let shared = self.is_shared();
        let Some(w) = self.watching.as_ref().filter(|w| !w.live && !shared) else { return };
        let now = SPEEDS.iter().rposition(|s| *s <= w.status.speed + 0.01).unwrap_or(0);
        let speed = SPEEDS[now.saturating_add_signed(by).min(SPEEDS.len() - 1)];
        self.video.with(|p| p.set_speed(speed));
        self.say(if speed == 1.0 { tr("Normal speed").into() } else { trf!("Speed {speed}×", speed = speed) });
        self.show_controls(tx);
    }

    /// Does what is on offer at the moment, if something is.
    fn take_offer(&mut self, tx: &mut Tx) -> bool {
        if self.up_next().is_some() {
            self.play_next(tx);
        } else if let Some(end) = self.watching.as_ref().and_then(Watching::intro_end) {
            self.seek(end, true);
        } else {
            return false;
        }
        true
    }

    pub(crate) fn on_player_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if matches!(event.key, Key::Media(_)) && !self.takes_media_key() {
            return true;
        }
        let volume = self.config.volume;
        let shown = self.watching.as_ref().is_some_and(|w| w.controls);
        match &event.key {
            Key::Escape | Key::BrowserBack | Key::Backspace => {
                if let Some(w) = self.watching.as_mut().filter(|w| w.menu.is_some()) {
                    w.menu = None;
                } else if self.listening {
                    self.listening = false;
                } else {
                    self.stop_watching(tx);
                }
            }
            Key::Text(t) => match t.to_lowercase().as_str() {
                " " | "k" => self.toggle_pause(tx),
                "j" => self.skip(-10.0, tx),
                "l" => self.skip(10.0, tx),
                "m" => self.toggle_mute(tx),
                "f" => tx.toggle_full_screen(),
                "a" => self.cycle(TrackKind::Audio, tx),
                "s" | "c" => self.cycle(TrackKind::Subtitle, tx),
                key @ ("g" | "h") => {
                    self.delay_subtitles(if key == "g" { -0.1 } else { 0.1 });
                    let now = self.watching.as_ref().map_or(0.0, |w| w.subtitle_delay);
                    self.say(trf!("Subtitles {time}", time = crate::format::offset(now)));
                }
                "+" | "=" => self.set_volume(volume + 5.0, tx),
                "-" => self.set_volume(volume - 5.0, tx),
                "<" => self.change_speed(-1, tx),
                ">" => self.change_speed(1, tx),
                "t" => self.meet(tx),
                "z" if !self.listening => self.cycle_picture(tx),
                "d" if !self.listening => self.inspecting = !self.inspecting,
                "q" if self.queue.is_some() && !self.listening => {
                    if let Some(w) = &mut self.watching {
                        w.menu = if w.menu == Some(Menu::Queue) { None } else { Some(Menu::Queue) };
                    }
                    self.show_controls(tx);
                    tx.animated();
                    tx.focus_when_shown("menu-chosen", true);
                }
                digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                    let part = f64::from(digit.as_bytes()[0] - b'0') / 10.0;
                    if let Some(to) = self.watching.as_ref().map(|w| w.duration() * part) {
                        self.seek(to, true);
                    }
                    self.show_controls(tx);
                }
                "n" => self.play_next(tx),
                "p" => self.play_previous(tx),
                "i" => {
                    if let Some(end) = self.watching.as_ref().and_then(Watching::intro_end) {
                        self.seek(end, true);
                    }
                }
                _ => return false,
            },
            Key::Media(MediaKey::PlayPause | MediaKey::Play | MediaKey::Pause) => self.toggle_pause(tx),
            Key::Media(MediaKey::Next) => self.play_next(tx),
            Key::Media(MediaKey::Previous) => self.play_previous(tx),
            Key::Media(MediaKey::FastForward) => self.skip(30.0, tx),
            Key::Media(MediaKey::Rewind) => self.skip(-10.0, tx),
            Key::Media(MediaKey::Stop) => self.stop_watching(tx),
            Key::Function(11) => tx.toggle_full_screen(),
            Key::Home => {
                self.seek(0.0, true);
                self.show_controls(tx);
            }
            Key::PageUp if self.watching.as_ref().is_some_and(|w| w.live) => self.play_previous(tx),
            Key::PageDown if self.watching.as_ref().is_some_and(|w| w.live) => self.play_next(tx),
            Key::PageUp | Key::PageDown => return self.skip_chapter(event.key == Key::PageDown, tx),
            // With a button focused, arrows move between buttons; these are what's left over.
            Key::Left if tx.focused().is_none() => self.skip(-10.0, tx),
            Key::Right if tx.focused().is_none() => self.skip(10.0, tx),
            Key::Enter if (!shown || tx.focused().is_none()) && self.take_offer(tx) => {}
            Key::Up | Key::Down | Key::Enter if !shown || tx.focused().is_none() => {
                self.show_controls(tx);
                tx.focus_when_shown("player-toggle", true);
            }
            Key::Left | Key::Right | Key::Up | Key::Down => self.show_controls(tx),
            _ => return false,
        }
        true
    }
}

fn languages(setting: &str) -> Vec<String> {
    setting.split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

impl Ui {
    pub(crate) fn close_menu(&mut self) {
        if let Some(w) = &mut self.watching {
            w.menu = None;
        }
    }

    pub(crate) fn retry(&mut self, tx: &mut Tx) {
        if self.retries_along() {
            return self.play_along(tx);
        }
        let Some(w) = &self.watching else { return };
        let item = w.playback.as_ref().map_or_else(|| w.item.clone(), |p| p.item.clone());
        self.start(&item, false, tx);
    }
}
