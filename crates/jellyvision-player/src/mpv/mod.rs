//! [`Player`] on libmpv.
//!
//! Two threads: one turns libmpv's events into [`Status`], the other draws. Commands are
//! asynchronous, so no caller ever waits for the decoder or the network.

#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod gpu_windows;
mod render;
mod software;

use crate::{
    Device, Facts, Fit, FrameSink, Media, Notify, Options, Phase, Player, PlayerError, Preferences, Status,
    SubtitleFile, Track, TrackKind,
};
use ffi::{Api, end_reason, event, format};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

/// How far the position moves before the UI hears of it. The scrub bar can't show less.
const TIME_STEP: f64 = 0.25;
/// The filter behind [`Preferences::even_volume`]: quick enough for a shout after a whisper.
const EVEN: &str = "lavfi=[dynaudnorm=f=250:g=15:p=0.9]";

pub(crate) struct Core {
    pub api: &'static Api,
    pub mpv: *mut ffi::Handle,
}

// SAFETY: mpv/client.h: "the client API is generally fully thread-safe"; the one exception,
// `mpv_wait_event`, is only called from the event thread.
unsafe impl Send for Core {}
// SAFETY: as above.
unsafe impl Sync for Core {}

impl Core {
    fn command(&self, args: &[&str]) {
        let Ok(args) = args.iter().map(|a| CString::new(*a)).collect::<Result<Vec<_>, _>>() else { return };
        let mut raw: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
        raw.push(std::ptr::null());
        // SAFETY: a null-terminated array of C strings that libmpv copies before returning.
        unsafe { (self.api.command)(self.mpv, 0, raw.as_ptr()) };
    }

    fn set(&self, name: &str, value: &str) {
        self.command(&["set", name, value]);
    }

    fn option(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        let (Ok(n), Ok(v)) = (CString::new(name), CString::new(value)) else { return Ok(()) };
        // SAFETY: two C strings, copied before returning.
        self.check(unsafe { (self.api.set_option)(self.mpv, n.as_ptr(), v.as_ptr()) }, name)
    }

    pub fn check(&self, code: c_int, what: &str) -> Result<(), PlayerError> {
        if code >= 0 { Ok(()) } else { Err(PlayerError::Failed(format!("{what}: {}", self.api.describe(code)))) }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: the last owner; both threads, and with them the render context, are gone.
        unsafe { (self.api.terminate)(self.mpv) };
    }
}

struct Shared {
    status: Mutex<Status>,
    /// What to do once the file is open: subtitle files to add.
    subtitles: Mutex<Vec<SubtitleFile>>,
    quit: AtomicBool,
    notify: Notify,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct MpvPlayer {
    core: Arc<Core>,
    shared: Arc<Shared>,
    events: Option<JoinHandle<()>>,
    renderer: Option<render::Renderer>,
    sink: Arc<dyn FrameSink>,
    preferences: Preferences,
    /// What libmpv was last told, by property. Telling it again can restart the sound.
    told: HashMap<&'static str, String>,
}

impl MpvPlayer {
    /// Loads libmpv and sets up rendering, so call it off the UI thread.
    pub fn new(sink: Arc<dyn FrameSink>, notify: Notify, options: &Options) -> Result<Self, PlayerError> {
        let api = Api::get()?;
        // SAFETY: creates a new instance or returns null.
        let mpv = unsafe { (api.create)() };
        if mpv.is_null() {
            return Err(PlayerError::Failed("out of resources".into()));
        }
        let core = Arc::new(Core { api, mpv });
        for (name, value) in [
            ("config", "no"),
            ("terminal", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("ytdl", "no"),
            ("vo", "libmpv"),
            ("idle", "yes"),
            // Stay on the last frame, so the end can offer the next episode over it.
            ("keep-open", "yes"),
            ("cache", "yes"),
            ("demuxer-max-bytes", "192MiB"),
            ("demuxer-max-back-bytes", "64MiB"),
            ("network-timeout", "20"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            // A cover inside a song isn't a video.
            ("audio-display", "no"),
            ("volume-max", "150"),
            // Media normally comes through the app itself; anything else gets no benefit of the doubt.
            ("tls-verify", "yes"),
            ("user-agent", concat!("JellyVision/", env!("CARGO_PKG_VERSION"))),
        ] {
            core.option(name, value)?;
        }
        if options.silent {
            core.option("ao", "null")?;
        }
        // SAFETY: configured and not yet initialised.
        core.check(unsafe { (core.api.initialize)(core.mpv) }, "start")?;

        let renderer = render::Renderer::start(core.clone(), sink.clone())?;
        // Only the GPU renderer can take frames straight from a hardware decoder.
        core.set("hwdec", if renderer.on_gpu { "auto-safe" } else { "auto-copy-safe" });

        for (id, (name, kind)) in OBSERVED.iter().enumerate() {
            let name = CString::new(*name).expect("no NUL in a property name");
            // SAFETY: a C string copied before returning.
            unsafe { (core.api.observe)(core.mpv, id as u64, name.as_ptr(), *kind) };
        }
        let shared = Arc::new(Shared {
            status: Mutex::default(),
            subtitles: Mutex::default(),
            quit: AtomicBool::new(false),
            notify,
        });
        let events = {
            let (core, shared) = (core.clone(), shared.clone());
            std::thread::Builder::new()
                .name("mpv-events".into())
                .spawn(move || event_loop(&core, &shared))
                .map_err(|e| PlayerError::Failed(e.to_string()))?
        };
        Ok(Self {
            core,
            shared,
            events: Some(events),
            renderer: Some(renderer),
            sink,
            preferences: Preferences::default(),
            told: HashMap::new(),
        })
    }

    /// Whether frames stay in video memory from decoder to screen.
    pub fn on_gpu(&self) -> bool {
        self.renderer.as_ref().is_some_and(|r| r.on_gpu)
    }

    fn tell(&mut self, name: &'static str, value: String) {
        if self.told.get(name) != Some(&value) {
            self.core.set(name, &value);
            self.told.insert(name, value);
        }
    }

    fn tell_preferences(&mut self) {
        let p = self.preferences.clone();
        let there = lock(&self.shared.status).devices.iter().any(|d| d.id == p.device);
        self.tell("audio-device", if there { p.device } else { "auto".into() });
        // Stretched, the picture has no shape to keep.
        self.tell("keepaspect", if p.fit == Fit::Stretch { "no" } else { "yes" }.into());
        self.tell("panscan", if p.fit == Fit::Fill { "1" } else { "0" }.into());
        self.tell(
            "video-aspect-override",
            match p.fit {
                Fit::Shape(w, h) => format!("{w}:{h}"),
                _ => "-1".into(),
            },
        );
        self.tell("audio-exclusive", if p.exclusive { "yes" } else { "no" }.into());
        // Sound that leaves undecoded can't be worked on, so evening it out goes first.
        self.tell("audio-spdif", if p.even_volume { String::new() } else { p.passthrough.join(",") });
        let speakers = match p.speakers {
            2 => "stereo",
            6 => "5.1",
            8 => "7.1",
            _ => "auto-safe",
        };
        self.tell("audio-channels", speakers.into());
        self.tell("af", if p.even_volume { EVEN.into() } else { String::new() });
        self.tell("audio-delay", format!("{:.3}", p.audio_delay));
        self.tell("sub-scale", format!("{:.2}", p.subtitle_size));
        self.tell("sub-pos", p.subtitle_position.to_string());
        self.tell("sub-font", if p.subtitle_font.is_empty() { "sans-serif".into() } else { p.subtitle_font });
        self.tell("sub-color", p.subtitle_color);
        self.tell("sub-border-style", if p.subtitle_box { "background-box" } else { "outline-and-shadow" }.into());
        self.tell("sub-back-color", if p.subtitle_box { "#C0000000" } else { "#00000000" }.into());
    }

    /// What libmpv itself says about one of its properties. Waits for it, so not for the UI.
    pub fn property(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        // SAFETY: a C string that outlives the call; the answer is null or one to free with libmpv.
        unsafe {
            let raw = (self.core.api.get)(self.core.mpv, name.as_ptr());
            if raw.is_null() {
                return None;
            }
            let value = CStr::from_ptr(raw).to_string_lossy().into_owned();
            (self.core.api.free)(raw.cast());
            Some(value)
        }
    }

    fn change(&self, f: impl FnOnce(&mut Status)) {
        f(&mut lock(&self.shared.status));
        (self.shared.notify)();
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        // The render context has to go before the instance it belongs to.
        self.renderer = None;
        self.shared.quit.store(true, Ordering::Release);
        // SAFETY: the instance lives until `core` drops, after this.
        unsafe { (self.core.api.wakeup)(self.core.mpv) };
        if let Some(events) = self.events.take() {
            let _ = events.join();
        }
    }
}

impl Player for MpvPlayer {
    fn load(&mut self, media: &Media) {
        *lock(&self.shared.subtitles) = media.subtitles.clone();
        self.change(|s| {
            // It starts where it was told to, so that is where it is while the network answers.
            *s = Status { phase: Phase::Loading, time: media.start.max(0.0), ..s.cleared() };
        });
        // The chosen device may have been plugged in since.
        self.tell_preferences();
        let core = &self.core;
        core.set("start", &format!("{:.3}", media.start.max(0.0)));
        core.set("alang", &media.audio_languages.join(","));
        core.set("slang", &media.subtitle_languages.join(","));
        core.set("aid", "auto");
        core.set("sid", if media.show_subtitles { "auto" } else { "no" });
        core.set("sub-delay", &format!("{:.3}", media.subtitle_delay));
        core.set("speed", "1");
        core.set("pause", "no");
        core.command(&["loadfile", &media.url, "replace"]);
    }

    fn stop(&mut self) {
        self.core.command(&["stop"]);
        self.sink.clear();
        self.change(|s| *s = s.cleared());
    }

    fn set_paused(&mut self, paused: bool) {
        self.core.set("pause", if paused { "yes" } else { "no" });
        self.change(|s| s.paused = paused);
    }

    fn seek(&mut self, to: f64, exact: bool) {
        let to = to.max(0.0);
        self.core.command(&["seek", &format!("{to:.3}"), if exact { "absolute+exact" } else { "absolute+keyframes" }]);
        // Show where it is going right away, not once the network has answered.
        self.change(|s| {
            s.time = if s.duration > 0.0 { to.min(s.duration) } else { to };
            if s.phase == Phase::Ended {
                s.phase = Phase::Playing;
            }
        });
    }

    fn set_volume(&mut self, percent: f64) {
        let percent = percent.clamp(0.0, 150.0);
        self.core.set("volume", &format!("{percent:.1}"));
        self.change(|s| s.volume = percent);
    }

    fn set_muted(&mut self, muted: bool) {
        self.core.set("mute", if muted { "yes" } else { "no" });
        self.change(|s| s.muted = muted);
    }

    fn set_speed(&mut self, speed: f64) {
        self.core.set("speed", &format!("{:.2}", speed.clamp(0.25, 4.0)));
    }

    fn prefer(&mut self, preferences: &Preferences) {
        self.preferences = preferences.clone();
        self.tell_preferences();
    }

    fn set_subtitle_delay(&mut self, seconds: f64) {
        self.core.set("sub-delay", &format!("{seconds:.3}"));
    }

    fn select(&mut self, kind: TrackKind, track: Option<i64>) {
        let name = match kind {
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        };
        self.core.set(name, &track.map_or("no".into(), |t| t.to_string()));
    }

    fn set_output_size(&mut self, width: u32, height: u32) {
        if let Some(r) = &self.renderer {
            r.resize(width, height);
        }
    }

    fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }
}

/// The properties followed, numbered by position.
const OBSERVED: &[(&str, c_int)] = &[
    ("time-pos", format::DOUBLE),
    ("duration", format::DOUBLE),
    ("demuxer-cache-time", format::DOUBLE),
    ("pause", format::FLAG),
    ("paused-for-cache", format::FLAG),
    ("eof-reached", format::FLAG),
    ("volume", format::DOUBLE),
    ("mute", format::FLAG),
    ("speed", format::DOUBLE),
    ("track-list", format::STRING),
    ("hwdec-current", format::STRING),
    ("frame-drop-count", format::INT64),
    ("audio-device-list", format::STRING),
    ("container-fps", format::DOUBLE),
    ("video-params/w", format::INT64),
    ("video-params/h", format::INT64),
    ("video-params/gamma", format::STRING),
    ("video-bitrate", format::DOUBLE),
    ("audio-params/channel-count", format::INT64),
    ("audio-params/samplerate", format::INT64),
    ("audio-bitrate", format::DOUBLE),
    ("cache-speed", format::INT64),
];

enum Value<'a> {
    Number(f64),
    Flag(bool),
    Text(&'a str),
}

fn event_loop(core: &Core, shared: &Shared) {
    loop {
        // SAFETY: only this thread waits; the event stays valid until the next wait.
        let e = unsafe { &*(core.api.wait_event)(core.mpv, -1.0) };
        if shared.quit.load(Ordering::Acquire) || e.id == event::SHUTDOWN {
            return;
        }
        let changed = match e.id {
            event::START_FILE => set_phase(shared, Phase::Loading),
            event::FILE_LOADED => {
                for s in lock(&shared.subtitles).drain(..) {
                    let show = if s.selected { "select" } else { "auto" };
                    core.command(&["sub-add", &s.url, show, &s.title, &s.language]);
                }
                set_phase(shared, Phase::Playing)
            }
            event::PLAYBACK_RESTART => true,
            event::END_FILE => {
                // SAFETY: `END_FILE` always carries this struct.
                let end = unsafe { &*e.data.cast::<ffi::EventEndFile>() };
                match end.reason {
                    end_reason::EOF => set_phase(shared, Phase::Ended),
                    end_reason::ERROR => set_phase(shared, Phase::Failed(core.api.describe(end.error))),
                    // Stopped or replaced: whoever did it has already set the phase.
                    _ => false,
                }
            }
            event::PROPERTY_CHANGE => {
                // SAFETY: `PROPERTY_CHANGE` always carries this struct.
                let property = unsafe { &*e.data.cast::<ffi::EventProperty>() };
                let name = OBSERVED.get(e.reply_userdata as usize).map_or("", |(name, _)| *name);
                // SAFETY: the format says what `data` points at.
                let value = unsafe { read(property.format, property.data) };
                apply(&mut lock(&shared.status), name, value)
            }
            _ => false,
        };
        if changed {
            (shared.notify)();
        }
    }
}

/// # Safety
/// `data` must point at a value of `kind`, as libmpv promises for its events.
unsafe fn read<'a>(kind: c_int, data: *mut c_void) -> Option<Value<'a>> {
    if data.is_null() {
        return None;
    }
    // SAFETY: the caller's promise.
    unsafe {
        match kind {
            format::DOUBLE => Some(Value::Number(*data.cast::<f64>())),
            format::INT64 => Some(Value::Number(*data.cast::<i64>() as f64)),
            format::FLAG => Some(Value::Flag(*data.cast::<c_int>() != 0)),
            format::STRING => CStr::from_ptr(*data.cast::<*const std::ffi::c_char>()).to_str().ok().map(Value::Text),
            _ => None,
        }
    }
}

fn set_phase(shared: &Shared, phase: Phase) -> bool {
    let mut s = lock(&shared.status);
    let changed = s.phase != phase;
    s.phase = phase;
    changed
}

/// Files a property under the status. Returns whether the UI would show anything new.
fn apply(s: &mut Status, name: &str, value: Option<Value<'_>>) -> bool {
    let before = |old: f64, new: f64| (old / TIME_STEP).floor() != (new / TIME_STEP).floor();
    match (name, value) {
        ("time-pos", Some(Value::Number(v))) => {
            let shown = before(s.time, v);
            s.time = v;
            shown
        }
        ("demuxer-cache-time", Some(Value::Number(v))) => {
            // Reported many times a second while downloading.
            let shown = (s.buffered - v).abs() >= 1.0;
            if shown {
                s.buffered = v;
            }
            shown
        }
        ("duration", Some(Value::Number(v))) => replace(&mut s.duration, v),
        ("container-fps", Some(Value::Number(v))) => replace(&mut s.fps, v),
        ("volume", Some(Value::Number(v))) => replace(&mut s.volume, v),
        ("speed", Some(Value::Number(v))) => replace(&mut s.speed, v),
        ("frame-drop-count", Some(Value::Number(v))) => {
            s.dropped_frames = v as i64;
            false
        }
        ("pause", Some(Value::Flag(v))) => replace(&mut s.paused, v),
        ("paused-for-cache", Some(Value::Flag(v))) => replace(&mut s.buffering, v),
        ("mute", Some(Value::Flag(v))) => replace(&mut s.muted, v),
        ("eof-reached", Some(Value::Flag(true))) => replace(&mut s.phase, Phase::Ended),
        ("hwdec-current", Some(Value::Text(v))) => {
            replace(&mut s.decoder, if v == "no" { String::new() } else { v.to_owned() })
        }
        ("audio-device-list", Some(Value::Text(v))) => replace(&mut s.devices, devices(v)),
        ("track-list", Some(Value::Text(v))) => {
            (s.facts.video_codec, s.facts.audio_codec) = codecs(v);
            replace(&mut s.tracks, tracks(v))
        }
        (name, Some(value)) => {
            known(&mut s.facts, name, &value);
            // They change all the time. Whoever shows them draws often enough for the clock.
            false
        }
        _ => false,
    }
}

fn known(f: &mut Facts, name: &str, value: &Value<'_>) {
    match (name, value) {
        ("video-params/w", Value::Number(v)) => f.width = *v as i64,
        ("video-params/h", Value::Number(v)) => f.height = *v as i64,
        ("video-params/gamma", Value::Text(v)) => f.gamma = (*v).to_owned(),
        ("video-bitrate", Value::Number(v)) => f.video_bitrate = *v,
        ("audio-params/channel-count", Value::Number(v)) => f.channels = *v as i64,
        ("audio-params/samplerate", Value::Number(v)) => f.sample_rate = *v as i64,
        ("audio-bitrate", Value::Number(v)) => f.audio_bitrate = *v,
        ("cache-speed", Value::Number(v)) => f.network = *v,
        _ => {}
    }
}

/// Of the picture and the sound that play now.
fn codecs(json: &str) -> (String, String) {
    #[derive(serde::Deserialize)]
    struct Raw {
        #[serde(rename = "type")]
        kind: String,
        codec: Option<String>,
        #[serde(default)]
        selected: bool,
    }
    let raw: Vec<Raw> = serde_json::from_str(json).unwrap_or_default();
    let of = |kind: &str| raw.iter().find(|t| t.selected && t.kind == kind).and_then(|t| t.codec.clone());
    (of("video").unwrap_or_default(), of("audio").unwrap_or_default())
}

fn replace<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let changed = *slot != value;
    *slot = value;
    changed
}

/// The real devices. The list also names whole sound systems, which are no use to pick from.
fn devices(json: &str) -> Arc<[Device]> {
    #[derive(serde::Deserialize)]
    struct Raw {
        name: String,
        #[serde(default)]
        description: String,
    }
    let raw: Vec<Raw> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter()
        .filter(|d| d.name.contains('/'))
        .map(|d| Device { name: if d.description.is_empty() { d.name.clone() } else { d.description }, id: d.name })
        .collect()
}

fn tracks(json: &str) -> Arc<[Track]> {
    #[derive(serde::Deserialize)]
    struct Raw {
        id: i64,
        #[serde(rename = "type")]
        kind: String,
        title: Option<String>,
        lang: Option<String>,
        codec: Option<String>,
        #[serde(rename = "demux-channel-count")]
        channels: Option<i64>,
        #[serde(default)]
        selected: bool,
        #[serde(rename = "external-filename")]
        file: Option<String>,
    }
    let raw: Vec<Raw> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter()
        .filter_map(|t| {
            let kind = match t.kind.as_str() {
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            let title = t.title.filter(|t| !t.is_empty());
            if let (Some(title), Some(_)) = (&title, &t.file) {
                // The server's title already says all there is to say.
                return Some(Track { id: t.id, kind, label: title.clone(), selected: t.selected, file: t.file });
            }
            let mut parts: Vec<String> = Vec::new();
            parts.extend(title);
            parts.extend(t.lang.map(|l| l.to_uppercase()).filter(|l| !parts.iter().any(|p| p.eq_ignore_ascii_case(l))));
            parts.extend(t.codec.map(|c| c.to_uppercase()));
            parts.extend(t.channels.and_then(|c| match c {
                1 => Some("Mono".into()),
                2 => Some("Stereo".into()),
                6 => Some("5.1".into()),
                8 => Some("7.1".into()),
                _ => None,
            }));
            let label = if parts.is_empty() { format!("Track {}", t.id) } else { parts.join(" · ") };
            Some(Track { id: t.id, kind, label, selected: t.selected, file: t.file })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_are_labelled_for_people() {
        let list = tracks(
            r#"[{"id":1,"type":"video","codec":"hevc"},
                {"id":1,"type":"audio","lang":"eng","codec":"eac3","demux-channel-count":6,"selected":true},
                {"id":1,"type":"sub","title":"Signs","lang":"ger","codec":"ass"},{"id":2,"type":"sub"}]"#,
        );
        let labels: Vec<_> = list.iter().map(|t| (t.label.as_str(), t.selected)).collect();
        assert_eq!(labels, [("ENG · EAC3 · 5.1", true), ("Signs · GER · ASS", false), ("Track 2", false)]);
        assert!(tracks("not json").is_empty());
        let file =
            r#"[{"id":3,"type":"sub","title":"English - SRT","lang":"eng","codec":"subrip","external-filename":"u"}]"#;
        let file = &tracks(file)[0];
        assert_eq!((&*file.label, file.file.as_deref()), ("English - SRT", Some("u")));
    }

    #[test]
    fn only_real_devices_are_offered() {
        let list = devices(
            r#"[{"name":"auto","description":"Autoselect device"},{"name":"wasapi/{1}","description":"Speakers"},
                {"name":"openal","description":"Default"},{"name":"alsa/hw0","description":""}]"#,
        );
        let list: Vec<_> = list.iter().map(|d| (&*d.id, &*d.name)).collect();
        assert_eq!(list, [("wasapi/{1}", "Speakers"), ("alsa/hw0", "alsa/hw0")]);
    }

    #[test]
    fn a_ticking_clock_only_wakes_the_ui_when_the_display_moves() {
        let mut s = Status::default();
        let woken = (1..=60).filter(|i| apply(&mut s, "time-pos", Some(Value::Number(*i as f64 / 60.0)))).count();
        assert_eq!(woken, 4);
        assert_eq!(s.time, 1.0);
    }
}
