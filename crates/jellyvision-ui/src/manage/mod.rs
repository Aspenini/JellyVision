//! The dashboard: running the server, for those it lets.
//!
//! The server's settings are documents that grow with every version of it. So the pages here never
//! build one themselves: they keep the changes that were made ([`Office::edits`]) apart from what
//! the server said last, put them in when saving, and leave everything else as it was.

mod ask;
mod form;
mod pages;

pub(crate) use ask::dialogs;
pub(crate) use pages::view;

use crate::lang::{later, tr, trf};
use crate::state::{Page, Ui};
use crate::trouble::reason;
use ask::{Asking, Founding, Picking, Sure, Timing};
use jellyvision_core::api::{ApiError, Document, Shelves};
use jellyvision_core::{Command, Deed, Seen, Topic};
use rune::{TextEdit, Tx};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// How often what changes by itself is looked at again.
const AGAIN: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Section {
    #[default]
    Overview,
    Users,
    Libraries,
    Tasks,
    Plugins,
    Devices,
    Keys,
    Settings,
    Activity,
    Logs,
}

const SECTIONS: [(Section, &str); 10] = [
    (Section::Overview, later("Overview")),
    (Section::Users, later("Users")),
    (Section::Libraries, later("Libraries")),
    (Section::Tasks, later("Tasks")),
    (Section::Plugins, later("Plugins")),
    (Section::Devices, later("Devices")),
    (Section::Keys, later("Keys")),
    (Section::Settings, later("Server")),
    (Section::Activity, later("Activity")),
    (Section::Logs, later("Logs")),
];

/// What has a page of its own in the dashboard, mostly by its id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    User(String),
    Library(String),
    Task(String),
    Log(String),
    Plugin(String),
    /// Plugins to install.
    Packages,
    /// One part of the server's settings.
    Area(String),
}

impl Thing {
    pub(crate) fn key(&self) -> String {
        match self {
            Self::User(id) => format!("user-{id}"),
            Self::Library(id) => format!("library-{id}"),
            Self::Task(id) => format!("task-{id}"),
            Self::Log(name) => format!("log-{name}"),
            Self::Plugin(id) => format!("plugin-{id}"),
            Self::Packages => "packages".into(),
            Self::Area(part) => format!("area-{part}"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Office {
    /// Whether whoever is signed in runs the server.
    pub open: bool,
    pub section: Section,
    /// What the server said last.
    seen: HashMap<Topic, Seen>,
    failed: HashMap<Topic, ApiError>,
    /// Changes not saved yet: where in the document, and to what.
    edits: HashMap<Thing, Vec<(String, Value)>>,
    saving: Option<Thing>,
    look: f64,
    asking: Option<Asking>,
    sure: Option<Sure>,
    picking: Option<Picking>,
    timing: Option<Timing>,
    founding: Option<Founding>,
}

impl Office {
    fn users(&self) -> &[Document] {
        if let Some(Seen::Users(all, ..)) = self.seen.get(&Topic::Users) { all } else { &[] }
    }

    fn user(&self, id: &str) -> Option<&Document> {
        self.users().iter().find(|u| u["Id"] == id)
    }

    /// The libraries, from whichever answer has them.
    fn shelves(&self) -> &[Shelves] {
        match (self.seen.get(&Topic::Libraries), self.seen.get(&Topic::Users)) {
            (Some(Seen::Libraries(all)), _) | (_, Some(Seen::Users(_, all, _))) => all,
            _ => &[],
        }
    }

    fn shelf(&self, id: &str) -> Option<&Shelves> {
        self.shelves().iter().find(|l| l.item_id == id)
    }

    fn document(&self, thing: &Thing) -> Option<&Document> {
        match thing {
            Thing::User(id) => self.user(id).map(|u| &u["Policy"]),
            Thing::Library(id) => self.shelf(id).map(|l| &l.library_options),
            Thing::Plugin(id) => self.settings(&Topic::PluginSettings(id.clone())),
            Thing::Area(part) => self.settings(&Topic::Settings(part.clone())),
            _ => None,
        }
    }

    fn settings(&self, topic: &Topic) -> Option<&Document> {
        if let Some(Seen::Settings(all)) = self.seen.get(topic) { Some(all) } else { None }
    }

    fn document_mut(&mut self, thing: &Thing) -> Option<&mut Document> {
        let topic = match thing {
            Thing::User(id) => {
                let Some(Seen::Users(all, ..)) = self.seen.get_mut(&Topic::Users) else { return None };
                return all.iter_mut().find(|u| u["Id"] == **id).map(|u| &mut u["Policy"]);
            }
            Thing::Library(id) => {
                let Some(Seen::Libraries(all)) = self.seen.get_mut(&Topic::Libraries) else { return None };
                return all.iter_mut().find(|l| l.item_id == *id).map(|l| &mut l.library_options);
            }
            Thing::Plugin(id) => Topic::PluginSettings(id.clone()),
            Thing::Area(part) => Topic::Settings(part.clone()),
            _ => return None,
        };
        if let Some(Seen::Settings(all)) = self.seen.get_mut(&topic) { Some(all) } else { None }
    }

    /// A setting as it is on the page: changed here, or else as the server has it.
    fn value(&self, thing: &Thing, at: &str) -> Option<&Value> {
        let edited = self.edits.get(thing).and_then(|e| e.iter().find(|e| e.0 == at));
        edited.map(|e| &e.1).or_else(|| self.document(thing)?.pointer(at))
    }

    fn set(&mut self, thing: &Thing, at: &str, value: Value) {
        let same = self.document(thing).and_then(|d| d.pointer(at)) == Some(&value);
        let edits = self.edits.entry(thing.clone()).or_default();
        edits.retain(|e| e.0 != at);
        if !same {
            edits.push((at.to_owned(), value));
        }
    }

    fn is_changed(&self, thing: &Thing) -> bool {
        self.edits.get(thing).is_some_and(|e| !e.is_empty())
    }

    /// The server's document with the changes in it.
    fn finished(&self, thing: &Thing) -> Option<Document> {
        let mut all = self.document(thing)?.clone();
        for (at, value) in self.edits.get(thing).into_iter().flatten() {
            if let Some(place) = all.pointer_mut(at) {
                *place = value.clone();
            }
        }
        Some(all)
    }

    /// The line being typed, and whether nobody should read it.
    pub fn question(&self) -> Option<(&TextEdit, bool)> {
        self.asking.as_ref().map(|a| (&a.edit, a.secret))
    }

    pub fn has_dialog(&self) -> bool {
        self.asking.is_some()
            || self.sure.is_some()
            || self.picking.is_some()
            || self.timing.is_some()
            || self.founding.is_some()
    }

    /// Everything `page` shows.
    fn topics(&self, page: &Page) -> Vec<Topic> {
        match page {
            Page::Office => match self.section {
                Section::Overview => vec![Topic::Overview],
                Section::Users => vec![Topic::Users],
                Section::Libraries => vec![Topic::Libraries],
                Section::Tasks => vec![Topic::Tasks],
                Section::Plugins => vec![Topic::Plugins],
                Section::Devices => vec![Topic::Devices],
                Section::Keys => vec![Topic::Keys],
                Section::Settings => vec![],
                Section::Activity => vec![Topic::Activity],
                Section::Logs => vec![Topic::Logs],
            },
            Page::Of(thing) => match thing {
                Thing::User(_) => vec![Topic::Users],
                Thing::Library(_) => vec![Topic::Libraries],
                Thing::Task(_) => vec![Topic::Tasks],
                Thing::Log(name) => vec![Topic::Log(name.clone())],
                Thing::Plugin(id) => vec![Topic::Plugins, Topic::PluginSettings(id.clone())],
                Thing::Packages => vec![Topic::Packages, Topic::Plugins],
                Thing::Area(part) => vec![Topic::Settings(part.clone())],
            },
            _ => vec![],
        }
    }
}

/// What to say once it is done, where the page itself doesn't show it.
fn said(deed: &Deed) -> Option<&'static str> {
    Some(match deed {
        Deed::Restart => later("The server is starting again. That can take a minute."),
        Deed::ShutDown => later("The server is shutting down."),
        Deed::Message { .. } => later("Sent."),
        Deed::ScanAll | Deed::Scan(_) => later("The server is looking for new files."),
        Deed::SetPassword(..) => later("The password was changed."),
        Deed::Install { .. } => later("Installed. It starts working once the server has been restarted."),
        Deed::SaveSettings(..) | Deed::SaveLibrary(..) | Deed::SavePolicy(..) | Deed::SavePluginSettings(..) => {
            later("Saved.")
        }
        _ => return None,
    })
}

impl Ui {
    pub(crate) fn administers(&mut self, yes: bool, tx: &mut Tx) {
        self.office.open = yes;
        if !yes && matches!(self.page(), Page::Office | Page::Of(_)) {
            self.go(Page::Home, tx);
        }
    }

    pub(crate) fn load_office(&mut self) {
        self.office.look = self.clock + AGAIN;
        for topic in self.office.topics(self.page()) {
            self.engine.send(Command::Look(topic));
        }
    }

    /// Some of it changes while one is looking.
    pub(crate) fn follow_office(&mut self, tx: &mut Tx) {
        let moves = match self.page() {
            Page::Office => matches!(self.office.section, Section::Overview | Section::Tasks | Section::Libraries),
            Page::Of(thing) => matches!(thing, Thing::Task(_)),
            _ => false,
        };
        if !moves || self.player_in_front() {
            return;
        }
        if self.clock >= self.office.look {
            self.load_office();
        }
        tx.wake_after(Duration::from_secs_f64((self.office.look - self.clock).max(0.1)));
    }

    pub(crate) fn looked(&mut self, topic: Topic, seen: Result<Seen, ApiError>) {
        match seen {
            Ok(seen) => {
                self.office.failed.remove(&topic);
                // Folders are looked at in passing, and there can be very many.
                if matches!(topic, Topic::Folders(_)) {
                    self.office.seen.retain(|t, _| !matches!(t, Topic::Folders(_)));
                }
                self.office.seen.insert(topic, seen);
            }
            Err(e) => drop(self.office.failed.insert(topic, e)),
        }
    }

    pub(crate) fn act_on(&mut self, deed: Deed) {
        self.engine.send(Command::Do(Box::new(deed)));
    }

    pub(crate) fn acted(&mut self, deed: &Deed, done: Result<(), ApiError>, tx: &mut Tx) {
        let thing = match deed {
            Deed::SavePolicy(id, _) | Deed::RemoveUser(id) => Some(Thing::User(id.clone())),
            Deed::SaveLibrary(id, _) => Some(Thing::Library(id.clone())),
            Deed::SavePluginSettings(id, _) | Deed::RemovePlugin { id, .. } => Some(Thing::Plugin(id.clone())),
            Deed::SaveSettings(part, _) => Some(Thing::Area(part.clone())),
            Deed::RemoveLibrary(name) => {
                let shelf = self.office.shelves().iter().find(|l| l.name == *name);
                shelf.map(|l| Thing::Library(l.item_id.clone()))
            }
            _ => None,
        };
        let removed = matches!(deed, Deed::RemoveUser(_) | Deed::RemoveLibrary(_) | Deed::RemovePlugin { .. });
        if !removed && thing.is_some() {
            self.office.saving = None;
        }
        if let Err(e) = done {
            return self.say(trf!("That didn't work. {why}", why = reason(&e)));
        }
        if let Some(thing) = thing {
            // Until the server is asked again, what was sent is what it has.
            let edits = self.office.edits.remove(&thing).unwrap_or_default();
            if let Some(all) = self.office.document_mut(&thing) {
                for (at, value) in edits {
                    if let Some(place) = all.pointer_mut(&at) {
                        *place = value;
                    }
                }
            }
            if removed && *self.page() == Page::Of(thing) {
                self.back(tx);
                self.ahead.clear();
            }
        }
        if let Some(what) = said(deed) {
            self.say(tr(what).into());
        }
        if matches!(self.page(), Page::Office | Page::Of(_)) {
            self.load_office();
        }
    }

    fn save(&mut self, thing: &Thing) {
        let Some(all) = self.office.finished(thing) else { return };
        self.office.saving = Some(thing.clone());
        self.act_on(match thing {
            Thing::User(id) => Deed::SavePolicy(id.clone(), all),
            Thing::Library(id) => Deed::SaveLibrary(id.clone(), all),
            Thing::Plugin(id) => Deed::SavePluginSettings(id.clone(), all),
            Thing::Area(part) => Deed::SaveSettings(part.clone(), all),
            Thing::Task(_) | Thing::Log(_) | Thing::Packages => return,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn changes_go_into_the_newest_document_and_leave_the_rest() {
        let thing = Thing::Area("network".into());
        let mut office = Office::default();
        let topic = Topic::Settings("network".into());
        let first = json!({ "Port": 1, "Deep": { "On": false }, "New": [1, 2] });
        office.seen.insert(topic.clone(), Seen::Settings(first));
        office.set(&thing, "/Port", json!(2));
        office.set(&thing, "/Deep/On", json!(true));
        assert_eq!(office.value(&thing, "/Port"), Some(&json!(2)));
        // Somebody else changed something meanwhile.
        office.seen.insert(topic, Seen::Settings(json!({ "Port": 1, "Deep": { "On": false }, "New": [3] })));
        assert_eq!(office.finished(&thing), Some(json!({ "Port": 2, "Deep": { "On": true }, "New": [3] })));
        office.set(&thing, "/Port", json!(1));
        office.set(&thing, "/Deep/On", json!(false));
        assert!(!office.is_changed(&thing), "back to how it was");
    }
}
