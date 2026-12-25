//! Watching together: what a group is asked for, and what it says. The server only keeps the
//! account; each device sees for itself to being at the right place at the right time.

use crate::{ApiError, Client, Repeating, moment_ms, or_default, seconds_to_ticks, stamp_ms, ticks_to_seconds};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Group {
    #[serde(rename = "GroupId", deserialize_with = "or_default")]
    pub id: String,
    #[serde(rename = "GroupName", deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub state: GroupState,
    /// Names, each once, however many devices somebody brought.
    #[serde(deserialize_with = "or_default")]
    pub participants: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum GroupState {
    #[default]
    Idle,
    /// Somebody is still loading.
    Waiting,
    Paused,
    Playing,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GroupNews {
    Joined(Group),
    Left,
    /// Somebody else, by name.
    Came(String),
    Went(String),
    State(GroupState),
    Queue(GroupQueue),
    Order(GroupOrder),
    /// It has ended meanwhile.
    Gone,
    /// It plays something this account may not see.
    Denied,
    /// The server doesn't count this device in any group.
    NotIn,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupQueue {
    /// Each with an id for its place, by which the group knows it, and the item's own.
    pub entries: Vec<(String, String)>,
    pub at: usize,
    pub start: f64,
    pub playing: bool,
    pub repeat: Repeating,
    pub shuffled: bool,
    /// Something is to start, rather than the queue having changed around what plays.
    pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupOrder {
    pub what: GroupWhat,
    /// The place in the queue that is meant.
    pub entry: String,
    pub position: f64,
    /// By the server's clock, in milliseconds since 1970.
    pub when: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupWhat {
    Unpause,
    Pause,
    Stop,
    Seek,
}

/// What a group is asked for. Entries are the ids of places in its queue.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    New(String),
    Join(String),
    Leave,
    Queue {
        items: Vec<String>,
        at: usize,
        start: f64,
    },
    Add {
        items: Vec<String>,
        next: bool,
    },
    Remove(String),
    Jump(String),
    /// Names the present one, so that several devices asking at once count as one.
    Next(String),
    Previous(String),
    Pause,
    Unpause,
    Stop,
    Seek(f64),
    Repeat(Repeating),
    Shuffle(bool),
    /// Whether the others needn't wait for this device.
    Ignore(bool),
    Buffering(Place),
    Ready(Place),
}

/// Where this device is.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub entry: String,
    pub time: f64,
    pub playing: bool,
}

impl Ask {
    /// `now` is the server's time.
    fn request(&self, now: i64) -> (&'static str, Value) {
        let entry = |id: &String| json!({ "PlaylistItemId": id });
        let place = |p: &Place| {
            json!({
                "When": stamp_ms(now),
                "PositionTicks": seconds_to_ticks(p.time),
                "IsPlaying": p.playing,
                "PlaylistItemId": p.entry,
            })
        };
        match self {
            Self::New(name) => ("New", json!({ "GroupName": name })),
            Self::Join(id) => ("Join", json!({ "GroupId": id })),
            Self::Leave => ("Leave", json!({})),
            Self::Queue { items, at, start } => (
                "SetNewQueue",
                json!({
                    "PlayingQueue": items,
                    "PlayingItemPosition": at,
                    "StartPositionTicks": seconds_to_ticks(*start),
                }),
            ),
            Self::Add { items, next } => {
                ("Queue", json!({ "ItemIds": items, "Mode": if *next { "QueueNext" } else { "Queue" } }))
            }
            Self::Remove(id) => (
                "RemoveFromPlaylist",
                json!({ "PlaylistItemIds": [id], "ClearPlaylist": false, "ClearPlayingItem": false }),
            ),
            Self::Jump(id) => ("SetPlaylistItem", entry(id)),
            Self::Next(id) => ("NextItem", entry(id)),
            Self::Previous(id) => ("PreviousItem", entry(id)),
            Self::Pause => ("Pause", json!({})),
            Self::Unpause => ("Unpause", json!({})),
            Self::Stop => ("Stop", json!({})),
            Self::Seek(to) => ("Seek", json!({ "PositionTicks": seconds_to_ticks(*to) })),
            Self::Repeat(how) => ("SetRepeatMode", json!({ "Mode": how.as_str() })),
            Self::Shuffle(on) => ("SetShuffleMode", json!({ "Mode": if *on { "Shuffle" } else { "Sorted" } })),
            Self::Ignore(on) => ("SetIgnoreWait", json!({ "IgnoreWait": on })),
            Self::Buffering(p) => ("Buffering", place(p)),
            Self::Ready(p) => ("Ready", place(p)),
        }
    }
}

impl Client {
    pub async fn groups(&self) -> Result<Vec<Group>, ApiError> {
        self.get("SyncPlay/List", &[]).await
    }

    pub async fn ask(&self, what: &Ask, now: i64) -> Result<(), ApiError> {
        let (path, body) = what.request(now);
        self.tell_group(path, &body).await
    }

    /// How long word takes to get to this device, in milliseconds.
    pub async fn ping(&self, ms: i64) -> Result<(), ApiError> {
        self.tell_group("Ping", &json!({ "Ping": ms })).await
    }

    /// When the server got the question, and when it sent the answer.
    pub async fn time(&self) -> Result<(i64, i64), ApiError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Times {
            request_reception_time: String,
            response_transmission_time: String,
        }
        let t: Times = self.get("GetUtcTime", &[]).await?;
        moment_ms(&t.request_reception_time)
            .zip(moment_ms(&t.response_transmission_time))
            .ok_or_else(|| ApiError::Decode("no time".into()))
    }
}

/// An update about the group, `None` for one of no use.
pub(crate) fn update(data: &Value) -> Option<GroupNews> {
    let about = &data["Data"];
    let name = || about.as_str().map(str::to_owned);
    Some(match data["Type"].as_str()? {
        "GroupJoined" => GroupNews::Joined(Group::deserialize(about).ok()?),
        "GroupLeft" => GroupNews::Left,
        "UserJoined" => GroupNews::Came(name()?),
        "UserLeft" => GroupNews::Went(name()?),
        "StateUpdate" => GroupNews::State(GroupState::deserialize(&about["State"]).ok()?),
        "PlayQueue" => GroupNews::Queue(queue(about)?),
        "NotInGroup" => GroupNews::NotIn,
        "GroupDoesNotExist" => GroupNews::Gone,
        "LibraryAccessDenied" => GroupNews::Denied,
        _ => return None,
    })
}

fn queue(data: &Value) -> Option<GroupQueue> {
    let word = |v: &Value| v.as_str().map(str::to_owned);
    let entry = |e: &Value| Some((word(&e["PlaylistItemId"])?, word(&e["ItemId"])?));
    Some(GroupQueue {
        entries: data["Playlist"].as_array()?.iter().filter_map(entry).collect(),
        // Less than nothing while nothing plays.
        at: data["PlayingItemIndex"].as_u64().unwrap_or(0) as usize,
        start: ticks_to_seconds(data["StartPositionTicks"].as_i64().unwrap_or(0)),
        playing: data["IsPlaying"].as_bool().unwrap_or(false),
        repeat: data["RepeatMode"].as_str().and_then(Repeating::of).unwrap_or_default(),
        shuffled: data["ShuffleMode"] == "Shuffle",
        fresh: matches!(data["Reason"].as_str()?, "NewPlaylist" | "SetCurrentItem" | "NextItem" | "PreviousItem"),
    })
}

pub(crate) fn order(data: &Value) -> Option<GroupOrder> {
    Some(GroupOrder {
        what: match data["Command"].as_str()? {
            "Unpause" => GroupWhat::Unpause,
            "Pause" => GroupWhat::Pause,
            "Stop" => GroupWhat::Stop,
            "Seek" => GroupWhat::Seek,
            _ => return None,
        },
        entry: data["PlaylistItemId"].as_str().unwrap_or_default().to_owned(),
        position: ticks_to_seconds(data["PositionTicks"].as_i64().unwrap_or(0)),
        when: moment_ms(data["When"].as_str()?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_is_understood() {
        let read = |text: &str| update(&serde_json::from_str(text).unwrap());
        let joined = r#"{"GroupId":"g","Type":"GroupJoined","Data":{"GroupId":"g","GroupName":"Friday",
            "State":"Waiting","Participants":["Ada","demo"],"LastUpdatedAt":"2026-01-02T03:04:05Z"}}"#;
        let Some(GroupNews::Joined(g)) = read(joined) else { panic!("not joined") };
        assert_eq!((&*g.id, &*g.name, g.state, g.participants.len()), ("g", "Friday", GroupState::Waiting, 2));
        let queue = r#"{"Type":"PlayQueue","Data":{"Reason":"NewPlaylist","Playlist":[
            {"ItemId":"film","PlaylistItemId":"p1"},{"ItemId":"film","PlaylistItemId":"p2"}],"PlayingItemIndex":1,
            "StartPositionTicks":300000000,"IsPlaying":true,"ShuffleMode":"Sorted","RepeatMode":"RepeatAll"}}"#;
        let Some(GroupNews::Queue(q)) = read(queue) else { panic!("no queue") };
        assert_eq!((q.entries.len(), q.at, q.start, q.playing), (2, 1, 30.0, true));
        assert_eq!((q.repeat, q.shuffled, q.fresh), (Repeating::All, false, true));
        assert_eq!(read(r#"{"Type":"StateUpdate","Data":{"State":"Playing","Reason":"Ready"}}"#), {
            Some(GroupNews::State(GroupState::Playing))
        });
        assert_eq!(read(r#"{"Type":"GroupLeft","Data":"g"}"#), Some(GroupNews::Left));
        assert_eq!(read(r#"{"Type":"Confetti","Data":1}"#), None);
    }

    #[test]
    fn orders_say_when() {
        let text = r#"{"PlaylistItemId":"p1","When":"2026-01-02T03:04:05.2500000Z","PositionTicks":15000000,
            "Command":"Unpause","EmittedAt":"2026-01-02T03:04:05Z"}"#;
        let o = order(&serde_json::from_str(text).unwrap()).unwrap();
        assert_eq!((o.what, o.position, o.when), (GroupWhat::Unpause, 1.5, 1_767_323_045_250));
        let ready = Ask::Ready(Place { entry: "p1".into(), time: 1.5, playing: false });
        let (path, body) = ready.request(1_767_323_045_250);
        assert_eq!((path, body["PositionTicks"].as_i64()), ("Ready", Some(15_000_000)));
        assert_eq!(body["When"], "2026-01-02T03:04:05.25Z");
    }
}
