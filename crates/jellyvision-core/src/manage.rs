//! Running the server: what there is to look at, and what can be done about it.

use crate::Password;
use jellyvision_api::{
    ApiError, Client, Counts, Document, Entry, Folder, Key, KnownDevice, LogFile, Package, PackageVersion, Plugin,
    Rating, Repository, ServerInfo, Shelves, Task, Trigger, Visitor,
};

const ACTIVITY: usize = 100;
/// As much of a log as anybody reads, from its end.
const LINES: usize = 600;

/// Something to look at. Asks for a [`Seen`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    Overview,
    Activity,
    Users,
    Libraries,
    Tasks,
    Plugins,
    Packages,
    Devices,
    Keys,
    Logs,
    Log(String),
    /// Of one part of the server; without a name, those of the server itself.
    Settings(String),
    PluginSettings(String),
    /// What is in a folder of the server's, or its drives.
    Folders(Option<String>),
}

#[derive(Clone, Debug)]
pub enum Seen {
    Overview(Box<Overview>),
    Activity(Vec<Entry>),
    /// With the libraries and ratings that say what they may see.
    Users(Vec<Document>, Vec<Shelves>, Vec<Rating>),
    Libraries(Vec<Shelves>),
    Tasks(Vec<Task>),
    Plugins(Vec<Plugin>),
    Packages(Vec<Package>, Vec<Repository>),
    Devices(Vec<KnownDevice>),
    Keys(Vec<Key>),
    Logs(Vec<LogFile>),
    /// Its last lines, the newest at the end.
    Log(Vec<String>),
    Settings(Document),
    Folders(Vec<Folder>),
}

#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub info: ServerInfo,
    pub counts: Counts,
    pub visitors: Vec<Visitor>,
    /// Those at work.
    pub tasks: Vec<Task>,
}

/// Something to do. It is done, or it isn't: nothing here is tried again by itself.
#[derive(Clone, Debug)]
pub enum Deed {
    Restart,
    ShutDown,
    Message {
        session: String,
        header: String,
        text: String,
    },
    /// Ends what somebody is playing.
    Stop(String),
    RunTask(String, bool),
    SetTriggers(String, Vec<Trigger>),
    ScanAll,
    Scan(String),
    AddLibrary {
        name: String,
        kind: String,
        folders: Vec<String>,
    },
    RemoveLibrary(String),
    RenameLibrary {
        name: String,
        to: String,
    },
    AddFolder {
        library: String,
        path: String,
    },
    RemoveFolder {
        library: String,
        path: String,
    },
    SaveLibrary(String, Document),
    AddUser(String, Password),
    RemoveUser(String),
    SaveUser(String, Document),
    SavePolicy(String, Document),
    SetPassword(String, Password),
    RemoveDevice(String),
    RenameDevice(String, String),
    AddKey(String),
    RemoveKey(Password),
    EnablePlugin {
        id: String,
        version: String,
        on: bool,
    },
    RemovePlugin {
        id: String,
        version: String,
    },
    Install {
        name: String,
        id: String,
        version: PackageVersion,
    },
    SaveRepositories(Vec<Repository>),
    SaveSettings(String, Document),
    SavePluginSettings(String, Document),
    AddTuner {
        kind: String,
        address: String,
    },
    RemoveTuner(String),
    AddListings(String),
    RemoveListings(String),
}

impl Deed {
    /// Whether it changes what there is to watch.
    pub(crate) fn moves_titles(&self) -> bool {
        use Deed::*;
        matches!(
            self,
            AddLibrary { .. } | RemoveLibrary(_) | RenameLibrary { .. } | AddFolder { .. } | RemoveFolder { .. }
        )
    }
}

pub(crate) async fn look(c: &Client, topic: &Topic) -> Result<Seen, ApiError> {
    Ok(match topic {
        Topic::Overview => {
            let (info, counts, visitors, tasks) = tokio::join!(c.server_info(), c.counts(), c.visitors(), c.tasks());
            let mut tasks = tasks?;
            tasks.retain(|t| t.is_running());
            let mut visitors = visitors?;
            // Those who are playing something first.
            visitors.sort_by_key(|v| v.now_playing_item.is_none());
            Seen::Overview(Box::new(Overview { info: info?, counts: counts.unwrap_or_default(), visitors, tasks }))
        }
        Topic::Activity => Seen::Activity(c.activity(ACTIVITY).await?),
        Topic::Users => {
            let (users, libraries, ratings) = tokio::join!(c.users(), c.shelves(), c.ratings());
            Seen::Users(users?, libraries?, ratings.unwrap_or_default())
        }
        Topic::Libraries => Seen::Libraries(c.shelves().await?),
        Topic::Tasks => {
            let mut all = c.tasks().await?;
            all.sort_by(|a, b| (&a.category, &a.name).cmp(&(&b.category, &b.name)));
            Seen::Tasks(all)
        }
        Topic::Plugins => {
            let mut all = c.plugins().await?;
            all.sort_by_key(|p| p.name.to_lowercase());
            Seen::Plugins(all)
        }
        Topic::Packages => {
            let (packages, from) = tokio::join!(c.packages(), c.repositories());
            let mut packages = packages?;
            packages.retain(|p| !p.versions.is_empty());
            packages.sort_by(|a, b| (&a.category, a.name.to_lowercase()).cmp(&(&b.category, b.name.to_lowercase())));
            Seen::Packages(packages, from?)
        }
        Topic::Devices => {
            let mut all = c.devices().await?;
            all.sort_by(|a, b| b.date_last_activity.cmp(&a.date_last_activity));
            Seen::Devices(all)
        }
        Topic::Keys => Seen::Keys(c.keys().await?),
        Topic::Logs => {
            let mut all = c.log_files().await?;
            all.sort_by(|a, b| b.date_modified.cmp(&a.date_modified));
            Seen::Logs(all)
        }
        Topic::Log(name) => {
            let text = c.log(name).await?;
            let lines: Vec<&str> = text.lines().collect();
            Seen::Log(lines[lines.len().saturating_sub(LINES)..].iter().map(|l| (*l).to_owned()).collect())
        }
        Topic::Settings(part) => Seen::Settings(c.settings(part).await?),
        Topic::PluginSettings(id) => Seen::Settings(c.plugin_settings(id).await?),
        Topic::Folders(path) => {
            let mut all = c.folders(path.as_deref()).await?;
            all.sort_by_key(|f| f.name.to_lowercase());
            Seen::Folders(all)
        }
    })
}

pub(crate) async fn act(c: &Client, deed: &Deed) -> Result<(), ApiError> {
    match deed {
        Deed::Restart => c.restart_server().await,
        Deed::ShutDown => c.shut_server_down().await,
        Deed::Message { session, header, text } => c.message(session, header, text).await,
        Deed::Stop(session) => c.steer(session, "Stop").await,
        Deed::RunTask(id, on) => c.run_task(id, *on).await,
        Deed::SetTriggers(id, all) => c.set_triggers(id, all).await,
        Deed::ScanAll => c.scan_all().await,
        Deed::Scan(library) => c.scan(library).await,
        Deed::AddLibrary { name, kind, folders } => c.add_library(name, kind, folders).await,
        Deed::RemoveLibrary(name) => c.remove_library(name).await,
        Deed::RenameLibrary { name, to } => c.rename_library(name, to).await,
        Deed::AddFolder { library, path } => c.add_folder(library, path).await,
        Deed::RemoveFolder { library, path } => c.remove_folder(library, path).await,
        Deed::SaveLibrary(id, options) => c.save_library(id, options).await,
        Deed::AddUser(name, password) => c.add_user(name, &password.0).await.map(drop),
        Deed::RemoveUser(id) => c.remove_user(id).await,
        Deed::SaveUser(id, user) => c.save_user(id, user).await,
        Deed::SavePolicy(id, policy) => c.save_policy(id, policy).await,
        Deed::SetPassword(id, password) => c.set_password(id, &password.0).await,
        Deed::RemoveDevice(id) => c.remove_device(id).await,
        Deed::RenameDevice(id, name) => c.rename_device(id, name).await,
        Deed::AddKey(app) => c.add_key(app).await,
        Deed::RemoveKey(key) => c.remove_key(&key.0).await,
        Deed::EnablePlugin { id, version, on } => c.enable_plugin(id, version, *on).await,
        Deed::RemovePlugin { id, version } => c.remove_plugin(id, version).await,
        Deed::Install { name, id, version } => c.install(name, id, version).await,
        Deed::SaveRepositories(all) => c.save_repositories(all).await,
        Deed::SaveSettings(part, settings) => c.save_settings(part, settings).await,
        Deed::SavePluginSettings(id, settings) => c.save_plugin_settings(id, settings).await,
        Deed::AddTuner { kind, address } => c.add_tuner(kind, address).await,
        Deed::RemoveTuner(id) => c.remove_tuner(id).await,
        Deed::AddListings(path) => c.add_listings(path).await,
        Deed::RemoveListings(id) => c.remove_listings(id).await,
    }
}
