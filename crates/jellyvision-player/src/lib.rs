//! Video playback behind an interface that knows nothing about the UI.
//!
//! A [`Player`] is told what to play and answers with a [`Status`]. Pictures go to a
//! [`FrameSink`], which the UI implements, on the player's own thread.

mod controls;
mod mpv;
mod screen;

use std::sync::Arc;

pub use controls::{Controls, NoControls, Now, Press, system_controls};
pub use mpv::MpvPlayer;
pub use screen::{FixedScreen, Screen, SystemScreen};

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("libmpv wasn't found. Install mpv, or put its library next to JellyVision.")]
    NotInstalled,
    #[error("This libmpv is too old")]
    TooOld,
    #[error("Video playback couldn't start: {0}")]
    Failed(String),
}

/// What to play.
#[derive(Clone, Default)]
pub struct Media {
    pub url: String,
    pub start: f64,
    /// Subtitle files that aren't inside the video.
    pub subtitles: Vec<SubtitleFile>,
    /// Preferred languages, best first, as ISO 639 codes.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    /// Off keeps subtitles hidden until the user picks one.
    pub show_subtitles: bool,
    /// Seconds they come after the sound; negative for before.
    pub subtitle_delay: f64,
}

#[derive(Clone, Default)]
pub struct SubtitleFile {
    pub url: String,
    pub title: String,
    pub language: String,
    /// Shows from the start.
    pub selected: bool,
}

/// Addresses can carry a session.
impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Media").field("start", &self.start).finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrackKind {
    #[default]
    Audio,
    Subtitle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub label: String,
    pub selected: bool,
    /// The address it came from, for a [`SubtitleFile`].
    pub file: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Playing,
    Ended,
    Failed(String),
}

/// Everything the controls show. Compared as a whole to tell whether anything changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub paused: bool,
    /// Waiting for the network with nothing left to show.
    pub buffering: bool,
    pub time: f64,
    pub duration: f64,
    /// How far ahead is already downloaded, as a position in the video.
    pub buffered: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub tracks: Arc<[Track]>,
    /// The decoder in use, such as `d3d11va-copy`; empty while decoding on the CPU.
    pub decoder: String,
    pub dropped_frames: i64,
    /// Frames a second, `0.0` while unknown.
    pub fps: f64,
    pub facts: Facts,
    /// Where sound can go. Known from the start, whatever is playing.
    pub devices: Arc<[Device]>,
}

/// Something that makes sound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// For [`Preferences::device`].
    pub id: String,
    pub name: String,
}

/// How a video is fitted to a screen of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// All of it, with bars where it ends.
    #[default]
    Whole,
    /// Without bars; what sticks out is cut off.
    Fill,
    /// Without bars, and out of shape.
    Stretch,
    /// Shown in this shape whatever the file says, width by height.
    Shape(u8, u8),
}

/// What arrives and how it is played, for those who want to know. Unknown is empty or zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub video_codec: String,
    pub width: i64,
    pub height: i64,
    /// `pq` and `hlg` are the high dynamic ranges.
    pub gamma: String,
    /// Bits a second.
    pub video_bitrate: f64,
    pub audio_codec: String,
    pub channels: i64,
    pub sample_rate: i64,
    pub audio_bitrate: f64,
    /// Bytes a second from the network.
    pub network: f64,
}

/// How everything played should look, sound and read.
#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    pub fit: Fit,
    /// A [`Device::id`]. Empty, or one that isn't there now, leaves it to the system.
    pub device: String,
    /// Formats a receiver decodes itself: `ac3`, `eac3`, `dts`, `dts-hd`, `truehd`.
    pub passthrough: Vec<String>,
    /// Keeps other programs off the device, and the system's mixer out of the way.
    pub exclusive: bool,
    /// Speakers to mix for: 2, 6 or 8. Anything else asks the device.
    pub speakers: u8,
    /// Brings loud and quiet passages closer together.
    pub even_volume: bool,
    /// Seconds the sound comes after the picture; negative for before.
    pub audio_delay: f64,
    /// `1.0` is as the subtitles were made.
    pub subtitle_size: f64,
    /// How far down the picture they stand, in percent.
    pub subtitle_position: u8,
    /// A font of this computer; empty for the player's own choice. Styled subtitles bring theirs.
    pub subtitle_font: String,
    /// `#RRGGBB`
    pub subtitle_color: String,
    /// On a dark box, for pictures too busy for an outline.
    pub subtitle_box: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            fit: Fit::Whole,
            device: String::new(),
            passthrough: Vec::new(),
            exclusive: false,
            speakers: 0,
            even_volume: false,
            audio_delay: 0.0,
            subtitle_size: 1.0,
            subtitle_position: 100,
            subtitle_font: String::new(),
            subtitle_color: "#FFFFFF".into(),
            subtitle_box: false,
        }
    }
}

impl Status {
    /// Nothing playing, but still what belongs to the user and the computer.
    pub(crate) fn cleared(&self) -> Self {
        let (volume, muted, devices) = (self.volume, self.muted, self.devices.clone());
        Self { volume, muted, devices, ..Self::default() }
    }
}

impl Default for Status {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            paused: false,
            buffering: false,
            time: 0.0,
            duration: 0.0,
            buffered: 0.0,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            tracks: Arc::new([]),
            decoder: String::new(),
            dropped_frames: 0,
            fps: 0.0,
            facts: Facts::default(),
            devices: Arc::new([]),
        }
    }
}

/// Every call returns at once; what it did shows up in [`Status`].
pub trait Player: Send {
    fn load(&mut self, media: &Media);
    fn stop(&mut self);
    fn set_paused(&mut self, paused: bool);
    /// `exact` lands on the very frame; otherwise the nearest keyframe, which is quick enough to
    /// follow a finger on the scrub bar.
    fn seek(&mut self, to: f64, exact: bool);
    /// Percent; over 100 amplifies.
    fn set_volume(&mut self, percent: f64);
    fn set_muted(&mut self, muted: bool);
    fn set_speed(&mut self, speed: f64);
    /// Counts for what is playing and for everything after it.
    fn prefer(&mut self, preferences: &Preferences);
    /// For what is playing now; see [`Media::subtitle_delay`].
    fn set_subtitle_delay(&mut self, seconds: f64);
    /// `None` turns the kind off.
    fn select(&mut self, kind: TrackKind, track: Option<i64>);
    /// The size the video is shown at, in pixels. Frames are never drawn larger than this.
    fn set_output_size(&mut self, width: u32, height: u32);
    fn status(&self) -> Status;
}

/// A finished picture in memory: four bytes a pixel, blue first, the last one meaningless.
pub struct MemoryFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A finished picture in video memory. Dropping it hands the texture back to the player.
#[cfg(windows)]
pub struct SharedFrame {
    pub width: u32,
    pub height: u32,
    /// An NT handle to a BGRA `ID3D11Texture2D`, the receiver's to close.
    pub handle: std::os::windows::io::OwnedHandle,
    pub release: Box<dyn FnOnce() + Send>,
}

/// Where pictures go. Called on the player's render thread.
pub trait FrameSink: Send + Sync {
    fn memory(&self, frame: MemoryFrame);
    /// A buffer the sink is done with, if it has one, so frames needn't allocate.
    fn recycled(&self) -> Option<Vec<u8>> {
        None
    }
    /// The graphics adapter that will read [`SharedFrame`]s, or `None` to get [`MemoryFrame`]s.
    #[cfg(windows)]
    fn adapter(&self) -> Option<(i32, u32)> {
        None
    }
    #[cfg(windows)]
    fn shared(&self, _frame: SharedFrame) {}
    /// Playback stopped: show nothing.
    fn clear(&self);
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Plays no sound at all, for tests.
    pub silent: bool,
}

/// Called from the player's threads whenever [`Player::status`] may have changed.
pub type Notify = Arc<dyn Fn() + Send + Sync>;
