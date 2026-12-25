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

/// Who is signed in where. The token is not here but in the [`SecretStore`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub server: String,
    pub server_id: String,
    pub server_name: String,
    pub user_id: String,
    pub user_name: String,
}

impl Account {
    /// The name the token is stored under.
    pub fn secret_name(&self) -> String {
        format!("{}/{}", self.server_id, self.user_id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub account: Option<Account>,
    /// Identifies this installation to servers. Made up once.
    pub device_id: String,
    pub theme: ThemeName,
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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            account: None,
            device_id: String::new(),
            theme: ThemeName::default(),
            reduced_motion: false,
            scale: 1.0,
            quality: Quality::default(),
            audio_language: String::new(),
            subtitle_language: String::new(),
            show_subtitles: false,
            autoplay_next: true,
            skip_intros: false,
            volume: 100.0,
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
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        assert_eq!(Config::load(dir.path()).theme, ThemeName::Midnight);
    }
}
