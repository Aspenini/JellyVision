//! The server's own affairs: users, libraries, tasks, plugins and settings, changed for real.

use serde_json::{Value, json};
use std::collections::HashMap;

pub struct Office {
    pub users: Vec<Value>,
    libraries: Vec<Value>,
    tasks: Vec<Value>,
    plugins: Vec<Value>,
    devices: Vec<Value>,
    keys: Vec<Value>,
    repositories: Value,
    settings: HashMap<String, Value>,
    plugin_settings: Value,
    restarting: bool,
    made: usize,
}

const DAY: i64 = 24 * 3600 * 10_000_000;

fn policy(administrator: bool) -> Value {
    json!({
        "IsAdministrator": administrator, "IsHidden": false, "IsDisabled": false, "EnableRemoteAccess": true,
        "EnableMediaPlayback": true, "EnableAudioPlaybackTranscoding": true, "EnableVideoPlaybackTranscoding": true,
        "EnablePlaybackRemuxing": true, "EnableContentDownloading": true, "EnableContentDeletion": false,
        "EnableLiveTvAccess": true, "EnableLiveTvManagement": administrator, "EnableAllFolders": true, "EnabledFolders": [],
        "EnableAllDevices": true, "EnabledDevices": [], "EnableAllChannels": true, "MaxParentalRating": null,
        "BlockedTags": [], "AllowedTags": [], "LoginAttemptsBeforeLockout": -1, "MaxActiveSessions": 0,
        "RemoteClientBitrateLimit": 0, "SyncPlayAccess": "CreateAndJoinGroups", "AccessSchedules": [], "BlockUnratedItems": [],
        "AuthenticationProviderId": "Default", "PasswordResetProviderId": "Default", "SomethingNewer": 7,
    })
}

fn library(name: &str, id: &str, kind: &str, folders: &[&str]) -> Value {
    json!({
        "Name": name, "ItemId": id, "CollectionType": kind, "Locations": folders,
        "LibraryOptions": {
            "Enabled": true, "EnableRealtimeMonitor": true, "SaveLocalMetadata": false, "PreferredMetadataLanguage": "",
            "MetadataCountryCode": "", "AutomaticRefreshIntervalDays": 0, "EnableChapterImageExtraction": false,
            "EnableTrickplayImageExtraction": true, "SeasonZeroDisplayName": "Specials", "AllowEmbeddedSubtitles": "AllowAll",
            "PathInfos": folders.iter().map(|f| json!({ "Path": f })).collect::<Vec<_>>(), "TypeOptions": [],
        },
    })
}

impl Office {
    pub fn new() -> Self {
        let user = |id: &str, name: &str, tag: Option<&str>, password: bool, runs: bool| {
            json!({
                "Id": id, "Name": name, "PrimaryImageTag": tag, "HasPassword": password, "Policy": policy(runs),
                "LastActivityDate": "2026-12-20T18:30:00.0000000Z", "Configuration": { "PlayDefaultAudioTrack": true },
            })
        };
        let task = |id: &str, name: &str, category: &str, about: &str, triggers: Value| {
            json!({
                "Id": id, "Name": name, "Category": category, "Description": about, "State": "Idle", "Triggers": triggers,
                "LastExecutionResult": { "Status": "Completed", "StartTimeUtc": "2026-12-25T02:00:00.0000000Z",
                    "EndTimeUtc": "2026-12-25T02:04:10.0000000Z" },
            })
        };
        let plugin = |id: &str, name: &str, version: &str, about: &str, own: bool| json!({ "Id": id, "Name": name, "Version": version, "Description": about, "CanUninstall": own, "Status": "Active" });
        let device = |id: &str, name: &str, app: &str, who: &str, day: u8| {
            json!({
                "Id": id, "Name": name, "AppName": app, "AppVersion": "1.4", "LastUserName": who,
                "DateLastActivity": format!("2026-12-{day:02}T19:12:00.0000000Z"),
            })
        };
        let settings = [
            (
                "",
                json!({
                    "ServerName": "Living Room", "PreferredMetadataLanguage": "en", "MetadataCountryCode": "GB",
                    "QuickConnectAvailable": true, "MinResumePct": 5, "MaxResumePct": 90, "MinResumeDurationSeconds": 300,
                    "LibraryMonitorDelay": 60, "RemoteClientBitrateLimit": 20_000_000, "ActivityLogRetentionDays": 30,
                    "LogFileRetentionDays": 3, "CachePath": "/cache", "MetadataPath": "/config/metadata",
                    "TrickplayOptions": { "EnableHwAcceleration": false, "Interval": 10_000, "WidthResolutions": [320] },
                    "SomethingNewer": { "Kept": true },
                }),
            ),
            (
                "network",
                json!({
                    "BaseUrl": "", "EnableHttps": false, "RequireHttps": false, "InternalHttpPort": 8096, "InternalHttpsPort": 8920,
                    "PublicHttpPort": 8096, "PublicHttpsPort": 8920, "EnableRemoteAccess": true, "EnableIPv4": true,
                    "EnableIPv6": false, "LocalNetworkSubnets": [], "KnownProxies": [], "RemoteIPFilter": [],
                    "IsRemoteIPFilterBlacklist": false, "CertificatePath": "", "CertificatePassword": "",
                }),
            ),
            (
                "encoding",
                json!({
                    "HardwareAccelerationType": "none", "EnableHardwareEncoding": true, "HardwareDecodingCodecs": ["h264", "vc1"],
                    "AllowHevcEncoding": false, "AllowAv1Encoding": false, "EnableTonemapping": false, "TonemappingAlgorithm": "bt2390",
                    "EncodingThreadCount": -1, "EncoderPreset": null, "H264Crf": 23, "H265Crf": 28, "EnableThrottling": false,
                    "ThrottleDelaySeconds": 180, "DownMixAudioBoost": 2.0, "TranscodingTempPath": "/cache/transcodes",
                }),
            ),
            ("branding", json!({ "LoginDisclaimer": "", "CustomCss": "", "SplashscreenEnabled": false })),
            (
                "livetv",
                json!({
                    "GuideDays": 7, "RecordingPath": "/recordings", "PrePaddingSeconds": 60, "PostPaddingSeconds": 120,
                    "TunerHosts": [{ "Id": "tuner1", "Type": "m3u", "Url": "http://aerial.local/channels.m3u" }],
                    "ListingProviders": [{ "Id": "guide1", "Type": "xmltv", "Path": "/config/guide.xml" }],
                }),
            ),
        ];
        Self {
            users: vec![user("user1", "demo", None, true, true), user("user2", "Mia", Some("mia"), false, false)],
            libraries: vec![
                library("Films", "library-movies", "movies", &["/media/films", "/media/more films"]),
                library("Series", "library-shows", "tvshows", &["/media/series"]),
                library("Music", "library-music", "music", &["/media/music"]),
                library("Photos", "library-photos", "homevideos", &["/media/photos"]),
                library("Books", "library-books", "books", &["/media/books"]),
            ],
            tasks: vec![
                task(
                    "scan",
                    "Scan Media Library",
                    "Library",
                    "Looks for new and removed files.",
                    json!([{ "Type": "IntervalTrigger", "IntervalTicks": DAY / 2 }]),
                ),
                task(
                    "trickplay",
                    "Generate Trickplay Images",
                    "Library",
                    "Makes the small pictures over the time line.",
                    json!([{ "Type": "DailyTrigger", "TimeOfDayTicks": DAY / 8 }]),
                ),
                task(
                    "logs",
                    "Clean Log Directory",
                    "Maintenance",
                    "Deletes log files that are more than 3 days old.",
                    json!([{ "Type": "StartupTrigger" }, { "Type": "WeeklyTrigger", "DayOfWeek": "Sunday", "TimeOfDayTicks": 0 }]),
                ),
                task(
                    "optimise",
                    "Optimise Database",
                    "Maintenance",
                    "Makes the database smaller and quicker.",
                    json!([]),
                ),
            ],
            plugins: vec![
                plugin("plugin-tmdb", "TMDb", "10.11.0.0", "Descriptions and pictures of films and series.", false),
                plugin("plugin-reports", "Reports", "18.0.0.0", "Lists of what is in the libraries.", true),
            ],
            devices: vec![
                device("dev-tv", "Bedroom", "Jellyfin Android TV", "demo", 24),
                device("dev-phone", "Mia's phone", "Finamp", "Mia", 22),
                device("dev-old", "Firefox", "Jellyfin Web", "demo", 3),
            ],
            keys: vec![
                json!({ "AccessToken": "made-up-key-one", "AppName": "Home automation", "DateCreated": "2026-02-01T10:00:00.0000000Z" }),
            ],
            repositories: json!([{ "Name": "Jellyfin Stable", "Url": "https://repo.jellyfin.org/files/plugin/manifest.json", "Enabled": true }]),
            settings: settings.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            plugin_settings: json!({ "TmdbApiKey": "", "IncludeAdult": false, "MaxCastMembers": 15, "HideMissingCastMembers": false, "Nested": { "A": 1 } }),
            restarting: false,
            made: 0,
        }
    }

    fn id(&mut self, what: &str) -> String {
        self.made += 1;
        format!("{what}-new{}", self.made)
    }

    /// `None` for what isn't its business.
    pub fn answer(
        &mut self,
        how: &str,
        parts: &[&str],
        query: &HashMap<String, String>,
        body: &Value,
    ) -> Option<Value> {
        let asked = |name: &str| query.get(name).cloned().unwrap_or_default();
        let listed = |all: &[Value]| json!({ "Items": all, "TotalRecordCount": all.len() });
        let find = |all: &mut Vec<Value>, key: &str, id: &str| all.iter().position(|v| v[key] == *id);
        Some(match (how, parts) {
            ("GET", ["Users"]) => json!(self.users),
            ("GET", ["Users", "Me"]) => self.users[0].clone(),
            ("POST", ["Users", "New"]) => {
                let id = self.id("user");
                let has = body["Password"].as_str().is_some_and(|p| !p.is_empty());
                let made = json!({ "Id": id, "Name": body["Name"], "HasPassword": has, "Policy": policy(false), "Configuration": {} });
                self.users.push(made.clone());
                made
            }
            ("POST", ["Users"]) => {
                let at = find(&mut self.users, "Id", &asked("userId"))?;
                self.users[at]["Name"] = body["Name"].clone();
                Value::Null
            }
            ("POST", ["Users", "Password"]) => {
                let at = find(&mut self.users, "Id", &asked("userId"))?;
                self.users[at]["HasPassword"] = json!(body["ResetPassword"] != true);
                Value::Null
            }
            ("POST", ["Users", id, "Policy"]) => {
                let at = find(&mut self.users, "Id", id)?;
                self.users[at]["Policy"] = body.clone();
                Value::Null
            }
            ("DELETE", ["Users", id]) => {
                let at = find(&mut self.users, "Id", id)?;
                self.users.remove(at);
                Value::Null
            }
            ("GET", ["Localization", "ParentalRatings"]) => {
                json!([{ "Name": "U", "Value": 0 }, { "Name": "PG", "Value": 8 }, { "Name": "12", "Value": 12 }, { "Name": "15", "Value": 15 },
                    { "Name": "18", "Value": 18 }])
            }
            ("GET", ["System", "Info"]) => {
                json!({ "ServerName": self.settings[""]["ServerName"], "Version": "10.11.0", "HasPendingRestart": self.restarting })
            }
            ("POST", ["System", "Restart"]) => {
                self.restarting = false;
                Value::Null
            }
            ("POST", ["System", "Shutdown"]) => Value::Null,
            ("GET", ["System", "ActivityLog", "Entries"]) => {
                let entry = |n: i64, name: &str, severity: &str| json!({ "Id": n, "Name": name, "ShortOverview": null, "Severity": severity, "Date": format!("2026-12-25T{:02}:20:00.0000000Z", 20 - n) });
                json!({ "TotalRecordCount": 4, "Items": [
                    entry(1, "demo has started playing Night Ferry on Bedroom", "Information"),
                    entry(2, "Mia has signed in", "Information"),
                    entry(3, "Failed login try from guest", "Error"),
                    entry(4, "Reports 18.0.0.0 was installed", "Information"),
                ] })
            }
            ("GET", ["Items", "Counts"]) => {
                json!({ "MovieCount": 300, "SeriesCount": 36, "EpisodeCount": 576, "AlbumCount": 12, "SongCount": 126, "BookCount": 8 })
            }
            ("GET", ["System", "Logs"]) => json!([
                { "Name": "log_20261225.log", "DateModified": "2026-12-25T20:00:00.0000000Z", "Size": 48_213 },
                { "Name": "log_20261224.log", "DateModified": "2026-12-24T23:59:00.0000000Z", "Size": 1_948_213 },
            ]),
            ("GET", ["System", "Configuration"]) => self.settings[""].clone(),
            ("GET", ["System", "Configuration", part]) => self.settings.get(*part)?.clone(),
            ("POST", ["System", "Configuration", rest @ ..]) => {
                let part = rest.first().copied().unwrap_or_default();
                self.restarting |= part == "network";
                self.settings.insert(part.to_owned(), body.clone())?;
                Value::Null
            }
            ("GET", ["ScheduledTasks"]) => {
                let all = json!(self.tasks);
                // Each look finds them a little further.
                for task in self.tasks.iter_mut().filter(|t| t["State"] == "Running") {
                    let done = task["CurrentProgressPercentage"].as_f64().unwrap_or(0.0) + 20.0;
                    task["CurrentProgressPercentage"] = json!(done);
                    if done > 100.0 {
                        task["State"] = json!("Idle");
                    }
                }
                all
            }
            ("POST" | "DELETE", ["ScheduledTasks", "Running", id]) => {
                let at = find(&mut self.tasks, "Id", id)?;
                self.tasks[at]["State"] = json!(if how == "POST" { "Running" } else { "Idle" });
                self.tasks[at]["CurrentProgressPercentage"] = json!(0.0);
                Value::Null
            }
            ("POST", ["ScheduledTasks", id, "Triggers"]) => {
                let at = find(&mut self.tasks, "Id", id)?;
                self.tasks[at]["Triggers"] = body.clone();
                Value::Null
            }
            ("POST", ["Library", "Refresh"]) => {
                self.tasks[0]["State"] = json!("Running");
                self.tasks[0]["CurrentProgressPercentage"] = json!(0.0);
                Value::Null
            }
            ("POST", ["Items", _, "Refresh"]) => Value::Null,
            ("GET", ["Library", "VirtualFolders"]) => json!(self.libraries),
            ("POST", ["Library", "VirtualFolders"]) => {
                let id = self.id("library");
                let paths = body["LibraryOptions"]["PathInfos"].as_array().cloned().unwrap_or_default();
                let paths: Vec<&str> = paths.iter().filter_map(|p| p["Path"].as_str()).collect();
                self.libraries.push(library(&asked("name"), &id, &asked("collectionType"), &paths));
                Value::Null
            }
            ("DELETE", ["Library", "VirtualFolders"]) => {
                let at = find(&mut self.libraries, "Name", &asked("name"))?;
                self.libraries.remove(at);
                Value::Null
            }
            ("POST", ["Library", "VirtualFolders", "Name"]) => {
                let at = find(&mut self.libraries, "Name", &asked("name"))?;
                self.libraries[at]["Name"] = json!(asked("newName"));
                Value::Null
            }
            ("POST", ["Library", "VirtualFolders", "Paths"]) => {
                let at = find(&mut self.libraries, "Name", body["Name"].as_str()?)?;
                self.libraries[at]["Locations"].as_array_mut()?.push(body["PathInfo"]["Path"].clone());
                Value::Null
            }
            ("DELETE", ["Library", "VirtualFolders", "Paths"]) => {
                let at = find(&mut self.libraries, "Name", &asked("name"))?;
                self.libraries[at]["Locations"].as_array_mut()?.retain(|l| *l != asked("path"));
                Value::Null
            }
            ("POST", ["Library", "VirtualFolders", "LibraryOptions"]) => {
                let at = find(&mut self.libraries, "ItemId", body["Id"].as_str()?)?;
                self.libraries[at]["LibraryOptions"] = body["LibraryOptions"].clone();
                Value::Null
            }
            ("GET", ["Environment", "Drives"]) => json!([{ "Name": "/", "Path": "/", "Type": "Directory" }]),
            ("GET", ["Environment", "DirectoryContents"]) => {
                let path = asked("path");
                let inside: &[&str] = match &*path {
                    "/" => &["media", "home", "backup"],
                    "/media" => &["films", "series", "music", "photos", "books", "home videos"],
                    _ => &[],
                };
                let base = path.trim_end_matches('/');
                json!(
                    inside
                        .iter()
                        .map(|n| json!({ "Name": n, "Path": format!("{base}/{n}"), "Type": "Directory" }))
                        .collect::<Vec<_>>()
                )
            }
            ("GET", ["Devices"]) => listed(&self.devices),
            ("DELETE", ["Devices"]) => {
                let at = find(&mut self.devices, "Id", &asked("id"))?;
                self.devices.remove(at);
                Value::Null
            }
            ("POST", ["Devices", "Options"]) => {
                let at = find(&mut self.devices, "Id", &asked("id"))?;
                self.devices[at]["CustomName"] = body["CustomName"].clone();
                Value::Null
            }
            ("GET", ["Auth", "Keys"]) => listed(&self.keys),
            ("POST", ["Auth", "Keys"]) => {
                let key = self.id("made-up-key");
                self.keys.push(json!({ "AccessToken": key, "AppName": asked("app"), "DateCreated": "2026-12-25T10:00:00.0000000Z" }));
                Value::Null
            }
            ("DELETE", ["Auth", "Keys", key]) => {
                let at = find(&mut self.keys, "AccessToken", key)?;
                self.keys.remove(at);
                Value::Null
            }
            ("GET", ["Plugins"]) => json!(self.plugins),
            ("POST", ["Plugins", id, _, what @ ("Enable" | "Disable")]) => {
                let at = find(&mut self.plugins, "Id", id)?;
                self.plugins[at]["Status"] = json!(if *what == "Enable" { "Restart" } else { "Disabled" });
                self.restarting = true;
                Value::Null
            }
            ("DELETE", ["Plugins", id, _]) => {
                let at = find(&mut self.plugins, "Id", id)?;
                self.plugins[at]["Status"] = json!("Deleted");
                self.restarting = true;
                Value::Null
            }
            ("GET", ["Plugins", "plugin-tmdb", "Configuration"]) => self.plugin_settings.clone(),
            ("GET", ["Plugins", _, "Configuration"]) => json!({}),
            ("POST", ["Plugins", "plugin-tmdb", "Configuration"]) => {
                self.plugin_settings = body.clone();
                Value::Null
            }
            ("GET", ["Packages"]) => {
                let package = |id: &str, name: &str, category: &str, about: &str| {
                    json!({
                        "guid": id, "name": name, "category": category, "overview": about, "description": about, "owner": "jellyfin",
                        "versions": [
                            { "version": "3.1.0.0", "changelog": "Quicker.", "repositoryName": "Jellyfin Stable",
                                "repositoryUrl": "https://repo.jellyfin.org/files/plugin/manifest.json" },
                            { "version": "3.0.0.0", "changelog": "", "repositoryName": "Jellyfin Stable",
                                "repositoryUrl": "https://repo.jellyfin.org/files/plugin/manifest.json" },
                        ],
                    })
                };
                json!([
                    package("plugin-reports", "Reports", "General", "Lists of what is in the libraries."),
                    package("plugin-trakt", "Trakt", "General", "Tells Trakt what has been watched."),
                    package("plugin-anidb", "AniDB & more", "Anime", "Descriptions of anime."),
                    package("plugin-subs", "Open Subtitles", "Subtitles", "Finds subtitles."),
                ])
            }
            ("POST", ["Packages", "Installed", name]) => {
                self.restarting = true;
                self.plugins.push(json!({
                    "Id": asked("assemblyGuid"), "Name": name, "Version": asked("version"), "Description": "", "CanUninstall": true,
                    "Status": "Restart",
                }));
                Value::Null
            }
            ("GET", ["Repositories"]) => self.repositories.clone(),
            ("POST", ["Repositories"]) => {
                self.repositories = body.clone();
                Value::Null
            }
            ("POST", ["LiveTv", what @ ("TunerHosts" | "ListingProviders")]) => {
                let mut made = body.clone();
                made["Id"] = json!(self.id("tuner"));
                self.settings.get_mut("livetv")?[*what].as_array_mut()?.push(made.clone());
                made
            }
            ("DELETE", ["LiveTv", what @ ("TunerHosts" | "ListingProviders")]) => {
                self.settings.get_mut("livetv")?[*what].as_array_mut()?.retain(|t| t["Id"] != asked("id"));
                Value::Null
            }
            _ => return None,
        })
    }
}
