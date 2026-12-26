use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where things are kept. The app decides; tests use a temporary folder.
#[derive(Clone, Debug)]
pub struct Dirs {
    pub config: PathBuf,
    /// May be deleted at any time: everything in it can be fetched again.
    pub cache: PathBuf,
}

/// Keeps the sign-in token in the operating system's credential store.
pub trait SecretStore: Send + Sync {
    fn read(&self, account: &str) -> Option<String>;
    fn write(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeName {
    #[default]
    Midnight,
    Oled,
    Ember,
    Daylight,
}

/// The highest bitrate to ask for. Only `Original` never makes the server transcode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quality {
    #[default]
    Original,
    High,
    Medium,
    Low,
}

impl Quality {
    pub fn max_bitrate(self) -> Option<u64> {
        match self {
            Self::Original => None,
            Self::High => Some(20_000_000),
            Self::Medium => Some(8_000_000),
            Self::Low => Some(3_000_000),
        }
    }
}

/// How a video is fitted to a screen of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Picture {
    /// All of it, with bars where it ends.
    #[default]
    Whole,
    /// Without bars; what sticks out is cut off.
    Fill,
    /// Without bars, and out of shape.
    Stretch,
    /// As if it were made in this shape, for videos that say so wrongly.
    Wide,
    Old,
}

/// Who is signed in where. The token is not here but in the [`SecretStore`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub server: String,
    pub server_id: String,
    pub server_name: String,
    pub user_id: String,
    pub user_name: String,
    /// The tag of the picture the user has on the server.
    #[serde(default)]
    pub picture: Option<String>,
}

impl Account {
    /// The name the token is stored under.
    pub fn secret_name(&self) -> String {
        format!("{}/{}", self.server_id, self.user_id)
    }

    /// Whether both are the same user of the same server, whatever else has changed.
    pub fn is(&self, other: &Self) -> bool {
        (&self.server_id, &self.user_id) == (&other.server_id, &other.user_id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub account: Option<Account>,
    /// Everybody who has signed in here and not out again.
    pub accounts: Vec<Account>,
    /// Asks at every start who it is, with several accounts to choose from.
    pub ask_who: bool,
    /// Identifies this installation to servers. Made up once.
    pub device_id: String,
    pub theme: ThemeName,
    /// Of the interface: `de`, `pt-BR`. Empty for the system's.
    pub language: String,
    pub reduced_motion: bool,
    /// Size of everything, `1.0` for a desk, more for a sofa.
    pub scale: f32,
    pub quality: Quality,
    pub audio_language: String,
    pub subtitle_language: String,
    pub show_subtitles: bool,
    pub autoplay_next: bool,
    pub skip_intros: bool,
    pub volume: f64,
    pub picture: Picture,
    /// Rows of the home page by [`crate::HomeRow::id`], in the order they are wanted. Those that
    /// aren't named come after them.
    pub home_order: Vec<String>,
    pub home_hidden: Vec<String>,
    /// In full screen, gives the screen a refresh rate the video fits.
    pub match_refresh_rate: bool,
    /// The player's name for a sound device. Empty for the system's choice.
    pub audio_device: String,
    /// Formats a receiver decodes itself, by the player's names for them.
    pub passthrough: Vec<String>,
    pub exclusive_audio: bool,
    /// Speakers to mix for, `0` to ask the device.
    pub speakers: u8,
    pub even_volume: bool,
    /// Seconds the sound comes after the picture, for screens and receivers that take their time.
    pub audio_delay: f64,
    /// `1.0` is as they were made.
    pub subtitle_size: f64,
    /// How far down the picture they stand, in percent.
    pub subtitle_position: u8,
    /// Empty for the player's choice.
    pub subtitle_font: String,
    /// `#RRGGBB`
    pub subtitle_color: String,
    pub subtitle_box: bool,
    pub artwork_limit_mb: u64,
    /// How long each photo of a slideshow stays.
    pub slide_seconds: f64,
    /// Height of a book's letters.
    pub reading_size: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            account: None,
            accounts: Vec::new(),
            ask_who: false,
            device_id: String::new(),
            theme: ThemeName::default(),
            language: String::new(),
            reduced_motion: false,
            scale: 1.0,
            quality: Quality::default(),
            audio_language: String::new(),
            subtitle_language: String::new(),
            show_subtitles: false,
            autoplay_next: true,
            skip_intros: false,
            volume: 100.0,
            picture: Picture::default(),
            home_order: Vec::new(),
            home_hidden: Vec::new(),
            match_refresh_rate: false,
            audio_device: String::new(),
            passthrough: Vec::new(),
            exclusive_audio: false,
            speakers: 0,
            even_volume: false,
            audio_delay: 0.0,
            subtitle_size: 1.0,
            subtitle_position: 100,
            subtitle_font: String::new(),
            subtitle_color: "#FFFFFF".into(),
            subtitle_box: false,
            artwork_limit_mb: 1024,
            slide_seconds: 6.0,
            reading_size: 18.0,
        }
    }
}

impl Config {
    /// Reads the settings; anything missing or damaged falls back to its default, so a bad file
    /// never keeps the app from starting.
    pub fn load(dir: &Path) -> Self {
        let mut config: Self = std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        config.scale = if config.scale.is_finite() { config.scale.clamp(0.75, 2.5) } else { 1.0 };
        config.volume = if config.volume.is_finite() { config.volume.clamp(0.0, 150.0) } else { 100.0 };
        config.slide_seconds =
            if config.slide_seconds.is_finite() { config.slide_seconds.clamp(1.0, 600.0) } else { 6.0 };
        config.reading_size =
            if config.reading_size.is_finite() { config.reading_size.clamp(10.0, 60.0) } else { 18.0 };
        config.audio_delay = if config.audio_delay.is_finite() { config.audio_delay.clamp(-5.0, 5.0) } else { 0.0 };
        config.subtitle_size =
            if config.subtitle_size.is_finite() { config.subtitle_size.clamp(0.25, 4.0) } else { 1.0 };
        config.subtitle_position = config.subtitle_position.min(100);
        config.artwork_limit_mb = config.artwork_limit_mb.clamp(64, 65_536);
        if config.device_id.is_empty() {
            config.device_id = new_id();
        }
        config
    }

    /// Puts an account on the list, in the place it had if it was there.
    pub(crate) fn remember(&mut self, account: Account) {
        match self.accounts.iter_mut().find(|a| a.is(&account)) {
            Some(known) => *known = account,
            None => self.accounts.push(account),
        }
    }

    /// Replaces the file in one step, so a crash leaves either the old settings or the new ones.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let part = dir.join("settings.json.part");
        std::fs::write(&part, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(part, dir.join("settings.json"))
    }
}

/// 128 bits nobody else has. It only has to be unique, not unguessable.
fn new_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let random = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{:016x}{:016x}", random(), random())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Config::load(dir.path());
        assert_eq!(c.device_id.len(), 32);
        c.theme = ThemeName::Ember;
        c.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()), c);

        std::fs::write(dir.path().join("settings.json"), r#"{"scale": 900, "volume": 40}"#).unwrap();
        let odd = Config::load(dir.path());
        assert_eq!((odd.scale, odd.volume), (2.5, 40.0));
        let old = r#"{"account": {"server": "http://s", "server_id": "1", "server_name": "S", "user_id": "2", "user_name": "U"}}"#;
        std::fs::write(dir.path().join("settings.json"), old).unwrap();
        let old = Config::load(dir.path());
        assert!(old.account.is_some_and(|a| a.user_name == "U"), "from before there was a list");
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        assert_eq!(Config::load(dir.path()).theme, ThemeName::Midnight);
    }
}
