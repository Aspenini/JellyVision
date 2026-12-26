//! What only an administrator can see and do.
//!
//! What is shown and never sent back is typed. Settings, users and libraries go back whole, with
//! whatever a newer server has put into them, so those stay the documents they are.

use crate::{ApiError, Client, Item, PlayState, or_default};
use reqwest::Method;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// A document of the server's: read, changed in places, and sent back.
pub type Document = Value;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ServerInfo {
    #[serde(deserialize_with = "or_default")]
    pub server_name: String,
    #[serde(deserialize_with = "or_default")]
    pub version: String,
    #[serde(deserialize_with = "or_default")]
    pub has_pending_restart: bool,
}

/// How much of each kind there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Counts {
    pub movie_count: usize,
    pub series_count: usize,
    pub episode_count: usize,
    pub album_count: usize,
    pub song_count: usize,
    pub music_video_count: usize,
    pub book_count: usize,
}

/// An app that is connected, whoever's it is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Visitor {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub user_name: Option<String>,
    pub client: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub device_name: String,
    pub last_activity_date: Option<String>,
    pub now_playing_item: Option<Item>,
    #[serde(deserialize_with = "or_default")]
    pub play_state: PlayState,
    pub transcoding_info: Option<Converting>,
    #[serde(deserialize_with = "or_default")]
    pub supports_media_control: bool,
}

/// What the server does to a file while somebody plays it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Converting {
    #[serde(deserialize_with = "or_default")]
    pub is_video_direct: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_audio_direct: bool,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub bitrate: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Entry {
    #[serde(deserialize_with = "or_default")]
    pub id: i64,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub short_overview: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub date: String,
    #[serde(deserialize_with = "or_default")]
    pub severity: String,
}

/// Something the server does by itself from time to time.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Task {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub description: String,
    #[serde(deserialize_with = "or_default")]
    pub category: String,
    #[serde(deserialize_with = "or_default")]
    pub state: String,
    pub current_progress_percentage: Option<f64>,
    pub last_execution_result: Option<Outcome>,
    #[serde(deserialize_with = "or_default")]
    pub triggers: Vec<Trigger>,
}

impl Task {
    pub fn is_running(&self) -> bool {
        self.state == "Running"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Outcome {
    #[serde(deserialize_with = "or_default")]
    pub status: String,
    #[serde(deserialize_with = "or_default")]
    pub start_time_utc: String,
    #[serde(deserialize_with = "or_default")]
    pub end_time_utc: String,
    pub error_message: Option<String>,
}

/// When a task starts by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Trigger {
    /// `DailyTrigger`, `WeeklyTrigger`, `IntervalTrigger` or `StartupTrigger`.
    #[serde(rename = "Type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_of_day_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_of_week: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_runtime_ticks: Option<i64>,
}

/// A library as the server keeps it: a name for some folders.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Shelves {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub locations: Vec<String>,
    pub collection_type: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub item_id: String,
    pub library_options: Document,
    pub refresh_progress: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct KnownDevice {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub custom_name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub app_name: String,
    #[serde(deserialize_with = "or_default")]
    pub app_version: String,
    #[serde(deserialize_with = "or_default")]
    pub last_user_name: String,
    #[serde(deserialize_with = "or_default")]
    pub date_last_activity: String,
}

/// A way in for another program.
#[derive(Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Key {
    #[serde(deserialize_with = "or_default")]
    pub access_token: String,
    #[serde(deserialize_with = "or_default")]
    pub app_name: String,
    #[serde(deserialize_with = "or_default")]
    pub date_created: String,
}

/// The key itself stays out of logs.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Key").field("app_name", &self.app_name).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Plugin {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub version: String,
    #[serde(deserialize_with = "or_default")]
    pub description: String,
    #[serde(deserialize_with = "or_default")]
    pub can_uninstall: bool,
    /// `Active`, `Disabled`, `Restart`, `Deleted`, `Malfunctioned` and a few more.
    #[serde(deserialize_with = "or_default")]
    pub status: String,
}

/// A plugin there is to install.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Package {
    #[serde(deserialize_with = "or_default")]
    pub guid: String,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub description: String,
    #[serde(deserialize_with = "or_default")]
    pub overview: String,
    #[serde(deserialize_with = "or_default")]
    pub owner: String,
    #[serde(deserialize_with = "or_default")]
    pub category: String,
    /// The newest first.
    #[serde(deserialize_with = "or_default")]
    pub versions: Vec<PackageVersion>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PackageVersion {
    #[serde(deserialize_with = "or_default")]
    pub version: String,
    #[serde(deserialize_with = "or_default")]
    pub changelog: String,
    #[serde(deserialize_with = "or_default")]
    pub repository_name: String,
    #[serde(deserialize_with = "or_default")]
    pub repository_url: String,
}

/// Where plugins come from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Repository {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub url: String,
    #[serde(deserialize_with = "or_default")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LogFile {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub date_modified: String,
    #[serde(deserialize_with = "or_default")]
    pub size: i64,
}

/// A folder on the server.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Folder {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub path: String,
}

/// An age rating, and what it counts for.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Rating {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    pub value: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Items<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
}

type Query<'a> = &'a [(&'a str, &'a str)];

impl Client {
    /// Like [`Client::get`], for what comes wrapped in a page.
    async fn listed<T: DeserializeOwned>(&self, path: &str, query: Query<'_>) -> Result<Vec<T>, ApiError> {
        Ok(self.get::<Items<T>>(path, query).await?.items)
    }

    async fn tell(&self, how: Method, path: &str, query: Query<'_>, body: Option<&Value>) -> Result<(), ApiError> {
        let mut request = self.request(how, path)?.query(query);
        if let Some(body) = body {
            request = request.json(body);
        }
        request.send().await?.error_for_status()?;
        Ok(())
    }

    async fn post(&self, path: &str, query: Query<'_>) -> Result<(), ApiError> {
        self.tell(Method::POST, path, query, None).await
    }

    async fn hand_in(&self, path: &str, query: Query<'_>, body: &Value) -> Result<(), ApiError> {
        self.tell(Method::POST, path, query, Some(body)).await
    }

    async fn remove(&self, path: &str, query: Query<'_>) -> Result<(), ApiError> {
        self.tell(Method::DELETE, path, query, None).await
    }

    /// Whether whoever is signed in runs the server.
    pub async fn administers(&self) -> Result<bool, ApiError> {
        let me: Value = self.get("Users/Me", &[]).await?;
        Ok(me["Policy"]["IsAdministrator"] == true)
    }

    // ---- The server ----

    pub async fn server_info(&self) -> Result<ServerInfo, ApiError> {
        self.get("System/Info", &[]).await
    }

    pub async fn counts(&self) -> Result<Counts, ApiError> {
        self.get("Items/Counts", &[]).await
    }

    pub async fn restart_server(&self) -> Result<(), ApiError> {
        self.post("System/Restart", &[]).await
    }

    pub async fn shut_server_down(&self) -> Result<(), ApiError> {
        self.post("System/Shutdown", &[]).await
    }

    pub async fn visitors(&self) -> Result<Vec<Visitor>, ApiError> {
        self.get("Sessions", &[("activeWithinSeconds", "960")]).await
    }

    /// Shows a line of text on somebody's screen.
    pub async fn message(&self, session: &str, header: &str, text: &str) -> Result<(), ApiError> {
        let body = json!({ "Header": header, "Text": text, "TimeoutMs": 10_000 });
        self.hand_in(&format!("Sessions/{session}/Message"), &[], &body).await
    }

    pub async fn activity(&self, limit: usize) -> Result<Vec<Entry>, ApiError> {
        self.listed("System/ActivityLog/Entries", &[("limit", &limit.to_string())]).await
    }

    pub async fn log_files(&self) -> Result<Vec<LogFile>, ApiError> {
        self.get("System/Logs", &[]).await
    }

    pub async fn log(&self, name: &str) -> Result<String, ApiError> {
        let request = self.request(Method::GET, "System/Logs/Log")?.query(&[("name", name)]);
        Ok(request.send().await?.error_for_status()?.text().await?)
    }

    /// The server's settings, or with a name those of one part of it.
    pub async fn settings(&self, part: &str) -> Result<Document, ApiError> {
        self.get(&settings_path(part), &[]).await
    }

    pub async fn save_settings(&self, part: &str, settings: &Document) -> Result<(), ApiError> {
        self.hand_in(&settings_path(part), &[], settings).await
    }

    // ---- Tasks ----

    pub async fn tasks(&self) -> Result<Vec<Task>, ApiError> {
        self.get("ScheduledTasks", &[("isHidden", "false")]).await
    }

    pub async fn run_task(&self, id: &str, on: bool) -> Result<(), ApiError> {
        let how = if on { Method::POST } else { Method::DELETE };
        self.tell(how, &format!("ScheduledTasks/Running/{id}"), &[], None).await
    }

    pub async fn set_triggers(&self, id: &str, triggers: &[Trigger]) -> Result<(), ApiError> {
        self.hand_in(&format!("ScheduledTasks/{id}/Triggers"), &[], &json!(triggers)).await
    }

    // ---- Libraries ----

    pub async fn shelves(&self) -> Result<Vec<Shelves>, ApiError> {
        self.get("Library/VirtualFolders", &[]).await
    }

    /// Looks through every library for what is new or gone.
    pub async fn scan_all(&self) -> Result<(), ApiError> {
        self.post("Library/Refresh", &[]).await
    }

    pub async fn scan(&self, library: &str) -> Result<(), ApiError> {
        let query = [("recursive", "true"), ("metadataRefreshMode", "Default"), ("imageRefreshMode", "Default")];
        self.post(&format!("Items/{library}/Refresh"), &query).await
    }

    pub async fn add_library(&self, name: &str, kind: &str, folders: &[String]) -> Result<(), ApiError> {
        let mut query = vec![("name", name), ("refreshLibrary", "true")];
        // Without a kind it takes anything.
        if !kind.is_empty() {
            query.push(("collectionType", kind));
        }
        let paths: Vec<Value> = folders.iter().map(|f| json!({ "Path": f })).collect();
        let body = json!({ "LibraryOptions": { "Enabled": true, "PathInfos": paths } });
        self.hand_in("Library/VirtualFolders", &query, &body).await
    }

    pub async fn remove_library(&self, name: &str) -> Result<(), ApiError> {
        self.remove("Library/VirtualFolders", &[("name", name), ("refreshLibrary", "true")]).await
    }

    pub async fn rename_library(&self, name: &str, to: &str) -> Result<(), ApiError> {
        let query = [("name", name), ("newName", to), ("refreshLibrary", "true")];
        self.post("Library/VirtualFolders/Name", &query).await
    }

    pub async fn add_folder(&self, library: &str, path: &str) -> Result<(), ApiError> {
        let body = json!({ "Name": library, "PathInfo": { "Path": path } });
        self.hand_in("Library/VirtualFolders/Paths", &[("refreshLibrary", "true")], &body).await
    }

    pub async fn remove_folder(&self, library: &str, path: &str) -> Result<(), ApiError> {
        let query = [("name", library), ("path", path), ("refreshLibrary", "true")];
        self.remove("Library/VirtualFolders/Paths", &query).await
    }

    pub async fn save_library(&self, id: &str, options: &Document) -> Result<(), ApiError> {
        let body = json!({ "Id": id, "LibraryOptions": options });
        self.hand_in("Library/VirtualFolders/LibraryOptions", &[], &body).await
    }

    /// What is in a folder of the server's, or without one its drives.
    pub async fn folders(&self, path: Option<&str>) -> Result<Vec<Folder>, ApiError> {
        match path {
            None => self.get("Environment/Drives", &[]).await,
            Some(path) => {
                let query = [("path", path), ("includeFiles", "false"), ("includeDirectories", "true")];
                self.get("Environment/DirectoryContents", &query).await
            }
        }
    }

    // ---- Users ----

    pub async fn users(&self) -> Result<Vec<Document>, ApiError> {
        self.get("Users", &[]).await
    }

    /// Returns the new user's id.
    pub async fn add_user(&self, name: &str, password: &str) -> Result<String, ApiError> {
        let request = self.request(Method::POST, "Users/New")?.json(&json!({ "Name": name, "Password": password }));
        let made: Value = request.send().await?.error_for_status()?.json().await?;
        Ok(made["Id"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn remove_user(&self, id: &str) -> Result<(), ApiError> {
        self.remove(&format!("Users/{id}"), &[]).await
    }

    pub async fn save_user(&self, id: &str, user: &Document) -> Result<(), ApiError> {
        self.hand_in("Users", &[("userId", id)], user).await
    }

    pub async fn save_policy(&self, id: &str, policy: &Document) -> Result<(), ApiError> {
        self.hand_in(&format!("Users/{id}/Policy"), &[], policy).await
    }

    /// An empty one lets the user in by name alone.
    pub async fn set_password(&self, id: &str, password: &str) -> Result<(), ApiError> {
        // Taken away first. Then nobody has to know the old one, not even for their own account.
        self.hand_in("Users/Password", &[("userId", id)], &json!({ "ResetPassword": true })).await?;
        if password.is_empty() {
            return Ok(());
        }
        self.hand_in("Users/Password", &[("userId", id)], &json!({ "CurrentPw": "", "NewPw": password })).await
    }

    pub async fn ratings(&self) -> Result<Vec<Rating>, ApiError> {
        self.get("Localization/ParentalRatings", &[]).await
    }

    // ---- Devices and keys ----

    pub async fn devices(&self) -> Result<Vec<KnownDevice>, ApiError> {
        self.listed("Devices", &[]).await
    }

    /// Signs it out, too.
    pub async fn remove_device(&self, id: &str) -> Result<(), ApiError> {
        self.remove("Devices", &[("id", id)]).await
    }

    pub async fn rename_device(&self, id: &str, name: &str) -> Result<(), ApiError> {
        self.hand_in("Devices/Options", &[("id", id)], &json!({ "CustomName": name })).await
    }

    pub async fn keys(&self) -> Result<Vec<Key>, ApiError> {
        self.listed("Auth/Keys", &[]).await
    }

    pub async fn add_key(&self, app: &str) -> Result<(), ApiError> {
        self.post("Auth/Keys", &[("app", app)]).await
    }

    pub async fn remove_key(&self, key: &str) -> Result<(), ApiError> {
        self.remove(&format!("Auth/Keys/{key}"), &[]).await
    }

    // ---- Plugins ----

    pub async fn plugins(&self) -> Result<Vec<Plugin>, ApiError> {
        self.get("Plugins", &[]).await
    }

    pub async fn enable_plugin(&self, id: &str, version: &str, on: bool) -> Result<(), ApiError> {
        let what = if on { "Enable" } else { "Disable" };
        self.post(&format!("Plugins/{id}/{version}/{what}"), &[]).await
    }

    pub async fn remove_plugin(&self, id: &str, version: &str) -> Result<(), ApiError> {
        self.remove(&format!("Plugins/{id}/{version}"), &[]).await
    }

    pub async fn plugin_settings(&self, id: &str) -> Result<Document, ApiError> {
        self.get(&format!("Plugins/{id}/Configuration"), &[]).await
    }

    pub async fn save_plugin_settings(&self, id: &str, settings: &Document) -> Result<(), ApiError> {
        self.hand_in(&format!("Plugins/{id}/Configuration"), &[], settings).await
    }

    pub async fn packages(&self) -> Result<Vec<Package>, ApiError> {
        self.get("Packages", &[]).await
    }

    pub async fn install(&self, name: &str, id: &str, v: &PackageVersion) -> Result<(), ApiError> {
        let query = [("assemblyGuid", id), ("version", &*v.version), ("repositoryUrl", &*v.repository_url)];
        let mut url = self.address("Packages/Installed/")?;
        // Names have spaces, and may have more than that.
        url.path_segments_mut().map_err(|()| ApiError::BadUrl)?.pop_if_empty().push(name);
        let path = url.as_str().to_owned();
        self.post(&path, &query).await
    }

    pub async fn repositories(&self) -> Result<Vec<Repository>, ApiError> {
        self.get("Repositories", &[]).await
    }

    pub async fn save_repositories(&self, all: &[Repository]) -> Result<(), ApiError> {
        self.hand_in("Repositories", &[], &json!(all)).await
    }

    // ---- Television ----

    pub async fn add_tuner(&self, kind: &str, address: &str) -> Result<(), ApiError> {
        self.hand_in("LiveTv/TunerHosts", &[], &json!({ "Type": kind, "Url": address })).await
    }

    pub async fn remove_tuner(&self, id: &str) -> Result<(), ApiError> {
        self.remove("LiveTv/TunerHosts", &[("id", id)]).await
    }

    /// Where the guide comes from: a file in the XMLTV format, by its path or address.
    pub async fn add_listings(&self, path: &str) -> Result<(), ApiError> {
        let body = json!({ "Type": "xmltv", "Path": path, "EnableAllTuners": true });
        self.hand_in("LiveTv/ListingProviders", &[], &body).await
    }

    pub async fn remove_listings(&self, id: &str) -> Result<(), ApiError> {
        self.remove("LiveTv/ListingProviders", &[("id", id)]).await
    }
}

fn settings_path(part: &str) -> String {
    if part.is_empty() { "System/Configuration".into() } else { format!("System/Configuration/{part}") }
}
