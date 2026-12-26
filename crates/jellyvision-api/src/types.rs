//! The parts of Jellyfin's API schema JellyVision reads and writes.
//!
//! Every field a server may omit is defaulted: plugins, old servers and restricted users all leave
//! things out, and one missing field must never cost the user a whole page.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Jellyfin counts time in 100 ns ticks.
pub const TICKS_PER_SECOND: i64 = 10_000_000;

pub fn ticks_to_seconds(ticks: i64) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

pub fn seconds_to_ticks(seconds: f64) -> i64 {
    (seconds.max(0.0) * TICKS_PER_SECOND as f64) as i64
}

/// `null` where the schema promises a value becomes that value's default.
pub(crate) fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    Movie,
    Series,
    Season,
    Episode,
    BoxSet,
    Video,
    Trailer,
    MusicVideo,
    MusicAlbum,
    MusicArtist,
    Audio,
    Playlist,
    Person,
    Folder,
    CollectionFolder,
    UserView,
    TvChannel,
    /// Something on television, between two times.
    Program,
    Photo,
    PhotoAlbum,
    Book,
    AudioBook,
    #[default]
    #[serde(other)]
    Other,
}

impl ItemKind {
    /// Music comes with square covers, and plays while something else is on screen.
    pub fn is_music(self) -> bool {
        matches!(self, Self::Audio | Self::MusicAlbum | Self::MusicArtist)
    }

    /// Whether there is only something to hear.
    pub fn is_sound(self) -> bool {
        matches!(self, Self::Audio | Self::AudioBook)
    }

    /// Whether pressing Play on the item itself starts something.
    pub fn is_playable(self) -> bool {
        matches!(
            self,
            Self::Movie
                | Self::Episode
                | Self::Video
                | Self::Trailer
                | Self::MusicVideo
                | Self::Audio
                | Self::AudioBook
                | Self::TvChannel
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "Movie",
            Self::Series => "Series",
            Self::Season => "Season",
            Self::Episode => "Episode",
            Self::BoxSet => "BoxSet",
            Self::Video => "Video",
            Self::Trailer => "Trailer",
            Self::MusicVideo => "MusicVideo",
            Self::MusicAlbum => "MusicAlbum",
            Self::MusicArtist => "MusicArtist",
            Self::Audio => "Audio",
            Self::Playlist => "Playlist",
            Self::Person => "Person",
            Self::Folder => "Folder",
            Self::CollectionFolder => "CollectionFolder",
            Self::UserView => "UserView",
            Self::TvChannel => "TvChannel",
            Self::Program => "Program",
            Self::Photo => "Photo",
            Self::PhotoAlbum => "PhotoAlbum",
            Self::Book => "Book",
            Self::AudioBook => "AudioBook",
            Self::Other => "Other",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "Movie" => Self::Movie,
            "Series" => Self::Series,
            "Season" => Self::Season,
            "Episode" => Self::Episode,
            "BoxSet" => Self::BoxSet,
            "Video" => Self::Video,
            "Trailer" => Self::Trailer,
            "MusicVideo" => Self::MusicVideo,
            "MusicAlbum" => Self::MusicAlbum,
            "MusicArtist" => Self::MusicArtist,
            "Audio" => Self::Audio,
            "Playlist" => Self::Playlist,
            "Person" => Self::Person,
            "Folder" => Self::Folder,
            "CollectionFolder" => Self::CollectionFolder,
            "UserView" => Self::UserView,
            "Photo" => Self::Photo,
            "PhotoAlbum" => Self::PhotoAlbum,
            "Book" => Self::Book,
            "AudioBook" => Self::AudioBook,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserData {
    #[serde(deserialize_with = "or_default")]
    pub playback_position_ticks: i64,
    #[serde(deserialize_with = "or_default")]
    pub play_count: i32,
    #[serde(deserialize_with = "or_default")]
    pub is_favorite: bool,
    #[serde(deserialize_with = "or_default")]
    pub played: bool,
    pub played_percentage: Option<f64>,
    pub unplayed_item_count: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Person {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    pub primary_image_tag: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaStream {
    /// `Video`, `Audio` or `Subtitle`.
    #[serde(rename = "Type", deserialize_with = "or_default")]
    pub kind: String,
    #[serde(deserialize_with = "or_default")]
    pub index: i32,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub display_title: Option<String>,
    pub title: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_default: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_forced: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_external: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub channels: Option<i32>,
    pub sample_rate: Option<i32>,
    /// Bits a second.
    pub bit_rate: Option<i64>,
    pub bit_depth: Option<i32>,
    pub profile: Option<String>,
    pub real_frame_rate: Option<f32>,
    /// `SDR`, `HDR10`, `DOVIWithHDR10`, `HLG`, ...
    pub video_range_type: Option<String>,
    /// Server-relative address of the subtitles as a file, where the player has to fetch them.
    pub delivery_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSource {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub name: Option<String>,
    pub container: Option<String>,
    pub size: Option<i64>,
    pub bitrate: Option<i64>,
    pub run_time_ticks: Option<i64>,
    #[serde(deserialize_with = "or_default")]
    pub supports_direct_play: bool,
    #[serde(deserialize_with = "or_default")]
    pub supports_direct_stream: bool,
    #[serde(deserialize_with = "or_default")]
    pub supports_transcoding: bool,
    pub transcoding_url: Option<String>,
    /// Of a channel the server has tuned in to. It stays so until told that nobody watches.
    pub live_stream_id: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub media_streams: Vec<MediaStream>,
    pub default_audio_stream_index: Option<i32>,
    pub default_subtitle_stream_index: Option<i32>,
}

/// One entry of the library: a film, a series, a season, an episode, a library view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub sort_name: Option<String>,
    #[serde(rename = "Type", deserialize_with = "or_default")]
    pub kind: ItemKind,
    pub collection_type: Option<String>,
    pub overview: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub taglines: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub genres: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub studios: Vec<Named>,
    pub production_year: Option<i32>,
    pub end_date: Option<String>,
    pub status: Option<String>,
    pub premiere_date: Option<String>,
    pub date_created: Option<String>,
    pub community_rating: Option<f32>,
    pub critic_rating: Option<f32>,
    pub official_rating: Option<String>,
    pub run_time_ticks: Option<i64>,
    pub index_number: Option<i32>,
    pub parent_index_number: Option<i32>,
    pub parent_id: Option<String>,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub season_id: Option<String>,
    pub season_name: Option<String>,
    pub child_count: Option<i32>,
    #[serde(deserialize_with = "or_default")]
    pub image_tags: HashMap<String, String>,
    #[serde(deserialize_with = "or_default")]
    pub backdrop_image_tags: Vec<String>,
    pub parent_backdrop_item_id: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub parent_backdrop_image_tags: Vec<String>,
    pub series_primary_image_tag: Option<String>,
    pub parent_logo_item_id: Option<String>,
    pub parent_logo_image_tag: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub people: Vec<Person>,
    #[serde(deserialize_with = "or_default")]
    pub media_sources: Vec<MediaSource>,
    #[serde(deserialize_with = "or_default")]
    pub user_data: UserData,
    #[serde(deserialize_with = "or_default")]
    pub chapters: Vec<Chapter>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub album_primary_image_tag: Option<String>,
    pub album_artist: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub album_artists: Vec<Named>,
    #[serde(deserialize_with = "or_default")]
    pub artists: Vec<String>,
    pub has_lyrics: Option<bool>,
    /// Of a photo, in pixels.
    pub width: Option<i32>,
    pub height: Option<i32>,
    /// What a photo was taken with, and how.
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    /// Seconds.
    pub exposure_time: Option<f64>,
    /// Millimetres.
    pub focal_length: Option<f64>,
    pub aperture: Option<f64>,
    pub iso_speed_rating: Option<i32>,
    /// As people know it: "5", or "5.1".
    pub channel_number: Option<String>,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    /// When it is on; it ends at `end_date`.
    pub start_date: Option<String>,
    pub episode_title: Option<String>,
    pub is_series: Option<bool>,
    /// Set while it is going to be recorded.
    pub timer_id: Option<String>,
    pub series_timer_id: Option<String>,
    /// What it adds to another title: "Trailer", "BehindTheScenes", "DeletedScene" and such.
    pub extra_type: Option<String>,
    /// On other people's sites.
    #[serde(deserialize_with = "or_default")]
    pub remote_trailers: Vec<Link>,
    /// The place it has in the playlist it was asked for from.
    pub playlist_item_id: Option<String>,
    /// Small pictures from all along the video, by media source and by width.
    #[serde(deserialize_with = "or_default")]
    pub trickplay: BTreeMap<String, BTreeMap<String, Trickplay>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Named {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Lyrics {
    #[serde(deserialize_with = "or_default")]
    pub lyrics: Vec<LyricLine>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LyricLine {
    #[serde(deserialize_with = "or_default")]
    pub text: String,
    /// When it is sung, in ticks, if the file says so.
    pub start: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Link {
    pub url: Option<String>,
    pub name: Option<String>,
}

/// Something to be recorded: one broadcast, or every one of a series.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Timer {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub channel_name: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    /// "New", "InProgress", "Completed" and such.
    pub status: Option<String>,
    pub series_timer_id: Option<String>,
    pub record_any_channel: Option<bool>,
}

/// Small pictures taken at even steps, many to a sheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Trickplay {
    pub width: u32,
    pub height: u32,
    /// How many pictures a sheet has across, and down.
    pub tile_width: u32,
    pub tile_height: u32,
    pub thumbnail_count: u32,
    /// Milliseconds from one to the next.
    pub interval: u32,
}

impl Trickplay {
    /// The sheet for a moment, and the column and row in it.
    pub fn at(&self, seconds: f64) -> Option<(u32, u32, u32)> {
        let sheet = self.tile_width.checked_mul(self.tile_height).filter(|n| *n > 0)?;
        if self.width == 0 || self.height == 0 || self.interval == 0 || self.thumbnail_count == 0 {
            return None;
        }
        let n = (seconds.max(0.0) * 1000.0 / f64::from(self.interval)) as u32;
        let n = n.min(self.thumbnail_count - 1);
        Some((n / sheet, n % sheet % self.tile_width, n % sheet / self.tile_width))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Chapter {
    #[serde(deserialize_with = "or_default")]
    pub start_position_ticks: i64,
    pub name: Option<String>,
}

impl Item {
    pub fn runtime_seconds(&self) -> Option<f64> {
        self.run_time_ticks.filter(|t| *t > 0).map(ticks_to_seconds)
    }

    /// How far through the item the user is, `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        if self.user_data.played {
            return 0.0;
        }
        if let Some(p) = self.user_data.played_percentage {
            return (p / 100.0).clamp(0.0, 1.0) as f32;
        }
        match self.run_time_ticks {
            Some(total) if total > 0 => {
                (self.user_data.playback_position_ticks as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ItemPage {
    #[serde(deserialize_with = "or_default")]
    pub items: Vec<Item>,
    #[serde(deserialize_with = "or_default")]
    pub total_record_count: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PublicInfo {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub server_name: String,
    #[serde(deserialize_with = "or_default")]
    pub version: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct User {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub primary_image_tag: Option<String>,
    /// Without one, the name is enough to sign in.
    pub has_password: Option<bool>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthResult {
    pub user: User,
    pub access_token: String,
    #[serde(default)]
    pub server_id: String,
}

/// The token stays out of logs and panics.
impl std::fmt::Debug for AuthResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthResult").field("user", &self.user).finish_non_exhaustive()
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QuickConnect {
    /// What the user types into an already signed-in client.
    pub code: String,
    /// What this client polls with; as good as a password until it is used.
    pub secret: String,
    #[serde(default)]
    pub authenticated: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackInfo {
    #[serde(deserialize_with = "or_default")]
    pub media_sources: Vec<MediaSource>,
    pub play_session_id: Option<String>,
    pub error_code: Option<String>,
}

/// An intro, recap, or credits range found by the server (Jellyfin 10.10 and later).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaSegment {
    #[serde(rename = "Type")]
    pub kind: String,
    pub start_ticks: i64,
    pub end_ticks: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SegmentPage {
    #[serde(deserialize_with = "or_default")]
    pub items: Vec<MediaSegment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PlayMethod {
    DirectPlay,
    DirectStream,
    Transcode,
}

/// The body of all three playback reports: start, progress and stop.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PlaybackReport {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: Option<String>,
    pub position_ticks: i64,
    pub is_paused: bool,
    pub is_muted: bool,
    pub can_seek: bool,
    pub play_method: PlayMethod,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_stream_id: Option<String>,
    pub volume_level: i32,
    /// See [`crate::Repeating::as_str`].
    pub repeat_mode: &'static str,
    pub playback_order: &'static str,
}

/// Another device that is signed in and takes orders.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Session {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub user_name: Option<String>,
    /// The app it runs.
    pub client: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub device_name: String,
    #[serde(deserialize_with = "or_default")]
    pub device_id: String,
    pub now_playing_item: Option<Item>,
    #[serde(deserialize_with = "or_default")]
    pub play_state: PlayState,
    #[serde(deserialize_with = "or_default")]
    pub supports_remote_control: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlayState {
    pub position_ticks: Option<i64>,
    #[serde(deserialize_with = "or_default")]
    pub is_paused: bool,
    pub volume_level: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageKind {
    Primary,
    Backdrop,
    Thumb,
    Logo,
    /// Of a person with an account. The item in [`ImageRef`] is then their id.
    User,
    /// A sheet of a video's small pictures, taken every so many milliseconds. It has no tag of
    /// its own: the one in [`ImageRef`] is the media source's id.
    Trickplay {
        sheet: u32,
        interval: u32,
    },
}

impl ImageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Backdrop => "Backdrop",
            Self::Thumb => "Thumb",
            Self::Logo => "Logo",
            Self::User => "User",
            Self::Trickplay { .. } => "Trickplay",
        }
    }
}

/// One picture at one size. The tag changes whenever the picture does, so a cached copy never
/// needs revalidating.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImageRef {
    pub item: String,
    pub kind: ImageKind,
    pub tag: String,
    pub width: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pictures_are_found_on_their_sheet() {
        let (width, height, interval) = (320, 180, 10_000);
        let t = Trickplay { width, height, tile_width: 10, tile_height: 10, thumbnail_count: 150, interval };
        assert_eq!(t.at(0.0), Some((0, 0, 0)));
        assert_eq!(t.at(129.9), Some((0, 2, 1)));
        assert_eq!(t.at(1000.0), Some((1, 0, 0)));
        assert_eq!(t.at(1e9), Some((1, 9, 4)), "the last one goes on to the end");
        assert_eq!(Trickplay::default().at(5.0), None);
    }
}
