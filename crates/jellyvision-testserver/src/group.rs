//! A group watching together, as the real server runs it but for the finer points.

use crate::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// How far this server's clock is ahead of everybody else's, in milliseconds.
pub const AHEAD: i64 = 300_000;
/// Until something starts, for word to get around.
const DELAY: i64 = 150;

/// The one asking through the app; anybody else is played by a test.
pub(crate) const US: &str = "demo";

pub(crate) struct Group {
    pub name: String,
    pub people: Vec<String>,
    pub state: &'static str,
    /// Place and item.
    entries: Vec<(String, String)>,
    at: usize,
    ticks: i64,
    /// When it was at `ticks`.
    since: i64,
    loading: Vec<String>,
    ignored: Vec<String>,
    resume: bool,
    repeat: String,
    shuffle: String,
    made: usize,
}

pub(crate) fn now() -> i64 {
    AHEAD + SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64)
}

pub(crate) fn stamp(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).unwrap_or_default().to_string()
}

impl Group {
    pub fn new(name: &str, person: &str) -> Self {
        Self {
            name: name.into(),
            people: vec![person.into()],
            state: "Idle",
            entries: Vec::new(),
            at: 0,
            ticks: 0,
            since: now(),
            loading: Vec::new(),
            ignored: Vec::new(),
            resume: true,
            repeat: "RepeatNone".into(),
            shuffle: "Sorted".into(),
            made: 0,
        }
    }

    pub fn info(&self) -> Value {
        json!({ "GroupId": "group1", "GroupName": self.name, "State": self.state, "Participants": self.people,
            "LastUpdatedAt": stamp(now()) })
    }

    /// Where it is now, in ticks.
    pub fn position(&self) -> i64 {
        self.ticks + if self.state == "Playing" { (now() - self.since).max(0) * 10_000 } else { 0 }
    }

    pub fn update(kind: &str, data: Value) -> (&'static str, Value) {
        ("SyncPlayGroupUpdate", json!({ "GroupId": "group1", "Type": kind, "Data": data }))
    }

    fn command(&self, what: &str) -> (&'static str, Value) {
        let entry = self.entries.get(self.at).map(|e| e.0.clone()).unwrap_or_default();
        let data = json!({ "GroupId": "group1", "PlaylistItemId": entry, "When": stamp(self.since),
            "PositionTicks": self.ticks, "Command": what, "EmittedAt": stamp(now()) });
        ("SyncPlayCommand", data)
    }

    fn queue(&self, reason: &str) -> (&'static str, Value) {
        let all: Vec<_> = self.entries.iter().map(|(p, i)| json!({ "ItemId": i, "PlaylistItemId": p })).collect();
        let at = if all.is_empty() { -1 } else { self.at as i64 };
        let data = json!({ "Reason": reason, "LastUpdate": stamp(now()), "Playlist": all, "PlayingItemIndex": at,
            "StartPositionTicks": self.position(), "IsPlaying": self.state == "Playing",
            "ShuffleMode": self.shuffle, "RepeatMode": self.repeat });
        Self::update("PlayQueue", data)
    }

    fn turn(&mut self, state: &'static str) -> (&'static str, Value) {
        self.state = state;
        Self::update("StateUpdate", json!({ "State": state, "Reason": "Ready" }))
    }

    fn hold(&mut self) {
        self.ticks = self.position();
        self.since = now();
    }

    /// Everybody loads the present one, or this place in it.
    fn wait(&mut self) {
        self.state = "Waiting";
        self.loading = self.people.iter().filter(|p| !self.ignored.contains(p)).cloned().collect();
        // The others here are quick, unless a test says otherwise.
        self.loading.retain(|p| p == US);
    }

    fn start(&mut self) -> Vec<(&'static str, Value)> {
        self.since = now() + DELAY;
        self.loading.clear();
        self.state = "Playing";
        vec![self.command("Unpause"), self.turn("Playing")]
    }

    fn go_to(&mut self, at: usize, reason: &str) -> Vec<(&'static str, Value)> {
        (self.at, self.ticks, self.resume) = (at, 0, true);
        self.state = "Waiting";
        let queue = self.queue(reason);
        self.wait();
        vec![queue]
    }

    /// `None` if it can't be understood.
    pub fn act(&mut self, who: &str, what: &str, body: &Value) -> Option<Vec<(&'static str, Value)>> {
        let texts = |v: &Value| -> Option<Vec<String>> {
            Some(v.as_array()?.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
        };
        let place = |s: &Self, id: &Value| s.entries.iter().position(|e| id == &*e.0);
        let present = place(self, &body["PlaylistItemId"]) == Some(self.at);
        Some(match what {
            "SetNewQueue" => {
                self.entries.clear();
                for item in texts(&body["PlayingQueue"])? {
                    self.made += 1;
                    self.entries.push((format!("place{}", self.made), item));
                }
                self.at = body["PlayingItemPosition"].as_u64()? as usize;
                self.state = "Waiting";
                self.ticks = body["StartPositionTicks"].as_i64()?;
                self.resume = true;
                let queue = self.queue("NewPlaylist");
                self.wait();
                vec![queue]
            }
            "Queue" => {
                let to = if body["Mode"] == "QueueNext" { self.at + 1 } else { self.entries.len() };
                for (n, item) in texts(&body["ItemIds"])?.into_iter().enumerate() {
                    self.made += 1;
                    self.entries.insert(to + n, (format!("place{}", self.made), item));
                }
                vec![self.queue(body["Mode"].as_str()?)]
            }
            "RemoveFromPlaylist" => {
                let gone = texts(&body["PlaylistItemIds"])?;
                let present = self.entries[self.at].0.clone();
                self.entries.retain(|e| !gone.contains(&e.0));
                self.at = self.entries.iter().position(|e| e.0 == present)?;
                vec![self.queue("RemoveItems")]
            }
            "SetPlaylistItem" => {
                let at = place(self, &body["PlaylistItemId"])?;
                self.go_to(at, "SetCurrentItem")
            }
            "NextItem" if present && self.at + 1 < self.entries.len() => self.go_to(self.at + 1, "NextItem"),
            "PreviousItem" if present && self.at > 0 => self.go_to(self.at - 1, "PreviousItem"),
            "NextItem" | "PreviousItem" => Vec::new(),
            "SetRepeatMode" => {
                self.repeat = body["Mode"].as_str()?.into();
                vec![self.queue("RepeatMode")]
            }
            "SetShuffleMode" => {
                self.shuffle = body["Mode"].as_str()?.into();
                vec![self.queue("ShuffleMode")]
            }
            "Pause" if self.state == "Waiting" => {
                self.resume = false;
                Vec::new()
            }
            "Pause" => {
                self.hold();
                self.state = "Paused";
                vec![self.command("Pause"), self.turn("Paused")]
            }
            "Unpause" => self.start(),
            "Stop" => {
                self.hold();
                self.state = "Idle";
                vec![self.command("Stop")]
            }
            "Seek" => {
                self.resume = self.state != "Paused";
                self.ticks = body["PositionTicks"].as_i64()?;
                self.since = now();
                self.wait();
                vec![self.command("Seek"), self.turn("Waiting")]
            }
            "SetIgnoreWait" => {
                self.ignored.retain(|p| p != who);
                if body["IgnoreWait"] == true {
                    self.ignored.push(who.into());
                    self.loading.retain(|p| p != who);
                }
                Vec::new()
            }
            "Buffering" => {
                if self.state == "Playing" {
                    self.hold();
                    self.resume = true;
                }
                self.loading.push(who.into());
                let pause = (who != US).then(|| self.command("Pause"));
                pause.into_iter().chain([self.turn("Waiting")]).collect()
            }
            "Ready" => {
                let when = body["When"].as_str()?.parse::<jiff::Timestamp>().ok()?.as_millisecond();
                assert!((when - now()).abs() < 2000, "{who} hasn't got the right time");
                if !present {
                    return Some(vec![self.queue("SetCurrentItem")]);
                }
                if self.state != "Waiting" {
                    return Some(vec![self.command(if self.state == "Playing" { "Unpause" } else { "Pause" })]);
                }
                if (body["PositionTicks"].as_i64()? - self.ticks).abs() > 5_000_000 {
                    return Some(vec![self.command("Seek")]);
                }
                self.loading.retain(|p| p != who);
                if !self.loading.is_empty() {
                    vec![self.command("Pause")]
                } else if self.resume {
                    self.start()
                } else {
                    self.since = now();
                    self.state = "Paused";
                    vec![self.command("Pause"), self.turn("Paused")]
                }
            }
            _ => return None,
        })
    }

    /// What somebody is sent who has just come.
    pub fn welcome(&mut self, who: &str) -> Vec<(&'static str, Value)> {
        if self.state == "Idle" {
            return vec![self.command("Stop")];
        }
        self.resume = self.state == "Playing" || self.state == "Waiting" && self.resume;
        self.hold();
        self.state = "Waiting";
        self.loading.push(who.into());
        vec![self.queue("NewPlaylist")]
    }
}
