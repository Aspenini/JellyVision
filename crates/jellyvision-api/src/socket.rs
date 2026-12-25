//! The line on which a server calls by itself: orders from other devices, and news of changes.

use crate::{ApiError, Client, GroupNews, UserData, group, ticks_to_seconds};
use futures_util::{SinkExt, StreamExt};
use reqwest::{StatusCode, Upgraded};
use serde::Deserialize;
use serde_json::Value;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::{Message, protocol::Role};

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The server hangs up on those it hasn't heard from for this many seconds.
    KeepAlive(u64),
    Order(Order),
    LibraryChanged,
    Group(GroupNews),
    UserData(Vec<(String, UserData)>),
}

/// What somebody at another device wants done here.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Play {
        items: Vec<String>,
        /// Which of them comes first.
        at: usize,
        start: f64,
        how: PlayHow,
    },
    Pause,
    Unpause,
    PlayPause,
    Stop,
    Next,
    Previous,
    Seek(f64),
    Forward,
    Rewind,
    Press(Button),
    Type(String),
    Volume(f64),
    Louder,
    Quieter,
    /// `None` turns it over.
    Mute(Option<bool>),
    Audio(i32),
    Subtitle(Option<i32>),
    Repeat(Repeating),
    Shuffle(bool),
    FullScreen,
    Controls,
    ChannelUp,
    ChannelDown,
    Show(String),
    Home,
    Search,
    Settings,
    Guide,
    Say {
        title: String,
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayHow {
    Now,
    /// After the present one.
    Next,
    /// After all others.
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Select,
    Back,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeating {
    #[default]
    None,
    All,
    One,
}

impl Repeating {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "RepeatNone",
            Self::All => "RepeatAll",
            Self::One => "RepeatOne",
        }
    }

    pub(crate) fn of(name: &str) -> Option<Self> {
        [Self::None, Self::All, Self::One].into_iter().find(|r| r.as_str() == name)
    }
}

/// The orders above by the server's names, for it to tell others what works here.
pub(crate) const ORDERS: &[&str] = &[
    "MoveUp",
    "MoveDown",
    "MoveLeft",
    "MoveRight",
    "PageUp",
    "PageDown",
    "Select",
    "Back",
    "SendString",
    "GoHome",
    "GoToSettings",
    "GoToSearch",
    "Guide",
    "DisplayContent",
    "DisplayMessage",
    "ToggleOsd",
    "ToggleFullscreen",
    "VolumeUp",
    "VolumeDown",
    "Mute",
    "Unmute",
    "ToggleMute",
    "SetVolume",
    "SetAudioStreamIndex",
    "SetSubtitleStreamIndex",
    "SetRepeatMode",
    "SetShuffleQueue",
    "SetPlaybackOrder",
    "ChannelUp",
    "ChannelDown",
    "PlayState",
    "PlayNext",
    "Play",
    "PlayMediaSource",
];

pub struct Socket(WebSocketStream<Upgraded>);

impl Client {
    pub async fn socket(&self) -> Result<Socket, ApiError> {
        let key = generate_key();
        let request = self
            .calling()?
            .get(self.address("socket")?)
            .header("Authorization", self.authorization())
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", &key);
        let answer = request.send().await?.error_for_status()?;
        let accepted =
            answer.headers().get("sec-websocket-accept").is_some_and(|a| *a == derive_accept_key(key.as_bytes()));
        if answer.status() != StatusCode::SWITCHING_PROTOCOLS || !accepted {
            return Err(ApiError::Status(answer.status().as_u16()));
        }
        Ok(Socket(WebSocketStream::from_raw_socket(answer.upgrade().await?, Role::Client, None).await))
    }
}

impl Socket {
    /// What the server says next, once it does. `None` after it hung up. Giving up on waiting
    /// loses nothing.
    pub async fn next(&mut self) -> Option<News> {
        loop {
            match self.0.next().await?.ok()? {
                Message::Text(text) => {
                    if let Some(news) = read(&text) {
                        return Some(news);
                    }
                }
                Message::Close(_) => return None,
                _ => {}
            }
        }
    }

    pub async fn keep_alive(&mut self) -> Result<(), ApiError> {
        self.0.send(Message::text(r#"{"MessageType":"KeepAlive"}"#)).await.map_err(|_| ApiError::Offline)
    }
}

/// `None` for anything this app has no use for.
fn read(text: &str) -> Option<News> {
    let mut all: Value = serde_json::from_str(text).ok()?;
    let data = all["Data"].take();
    Some(match all["MessageType"].as_str()? {
        "ForceKeepAlive" => News::KeepAlive(data.as_u64()?),
        "LibraryChanged" => News::LibraryChanged,
        "UserDataChanged" => {
            let list = data["UserDataList"].as_array()?.iter();
            let one = |d: &Value| Some((d["ItemId"].as_str()?.to_owned(), UserData::deserialize(d).ok()?));
            News::UserData(list.filter_map(one).collect())
        }
        "SyncPlayGroupUpdate" => News::Group(group::update(&data)?),
        "SyncPlayCommand" => News::Group(GroupNews::Order(group::order(&data)?)),
        "Play" => News::Order(play(&data)?),
        "Playstate" => News::Order(match data["Command"].as_str()? {
            "Pause" => Order::Pause,
            "Unpause" => Order::Unpause,
            "PlayPause" => Order::PlayPause,
            "Stop" => Order::Stop,
            "NextTrack" => Order::Next,
            "PreviousTrack" => Order::Previous,
            "Seek" => Order::Seek(ticks_to_seconds(data["SeekPositionTicks"].as_i64()?)),
            "FastForward" => Order::Forward,
            "Rewind" => Order::Rewind,
            _ => return None,
        }),
        "GeneralCommand" => News::Order(general(data["Name"].as_str()?, &data["Arguments"])?),
        _ => return None,
    })
}

fn play(data: &Value) -> Option<Order> {
    let items: Vec<_> = data["ItemIds"].as_array()?.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect();
    let how = match data["PlayCommand"].as_str()? {
        "PlayNext" => PlayHow::Next,
        "PlayLast" => PlayHow::Last,
        _ => PlayHow::Now,
    };
    let at = data["StartIndex"].as_u64().unwrap_or(0) as usize;
    let start = ticks_to_seconds(data["StartPositionTicks"].as_i64().unwrap_or(0));
    (!items.is_empty()).then_some(Order::Play { items, at, start, how })
}

fn general(name: &str, arguments: &Value) -> Option<Order> {
    // Everything arrives as text, numbers included, but not from every sender.
    let word = |name: &str| arguments[name].as_str().map(str::to_owned);
    let number = |name: &str| arguments[name].as_f64().or_else(|| arguments[name].as_str()?.parse().ok());
    Some(match name {
        "MoveUp" => Order::Press(Button::Up),
        "MoveDown" => Order::Press(Button::Down),
        "MoveLeft" => Order::Press(Button::Left),
        "MoveRight" => Order::Press(Button::Right),
        "PageUp" => Order::Press(Button::PageUp),
        "PageDown" => Order::Press(Button::PageDown),
        "Select" => Order::Press(Button::Select),
        "Back" => Order::Press(Button::Back),
        "SendString" => Order::Type(word("String")?),
        "GoHome" => Order::Home,
        "GoToSettings" => Order::Settings,
        "GoToSearch" => Order::Search,
        "Guide" => Order::Guide,
        "DisplayContent" => Order::Show(word("ItemId")?),
        "DisplayMessage" => Order::Say { title: word("Header").unwrap_or_default(), text: word("Text")? },
        "ToggleOsd" => Order::Controls,
        "ToggleFullscreen" => Order::FullScreen,
        "VolumeUp" => Order::Louder,
        "VolumeDown" => Order::Quieter,
        "Mute" => Order::Mute(Some(true)),
        "Unmute" => Order::Mute(Some(false)),
        "ToggleMute" => Order::Mute(None),
        "SetVolume" => Order::Volume(number("Volume")?.clamp(0.0, 100.0)),
        "SetAudioStreamIndex" => Order::Audio(number("Index")? as i32),
        "SetSubtitleStreamIndex" => Order::Subtitle(Some(number("Index")? as i32).filter(|n| *n >= 0)),
        "SetRepeatMode" => Order::Repeat(Repeating::of(&word("RepeatMode")?)?),
        "SetShuffleQueue" => Order::Shuffle(word("ShuffleMode")? == "Shuffle"),
        "SetPlaybackOrder" => Order::Shuffle(word("PlaybackOrder")? == "Shuffle"),
        "ChannelUp" => Order::ChannelUp,
        "ChannelDown" => Order::ChannelDown,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_are_understood_and_nonsense_is_let_be() {
        let order = |text: &str| match read(text) {
            Some(News::Order(order)) => Some(order),
            _ => None,
        };
        assert_eq!(read(r#"{"MessageType":"ForceKeepAlive","Data":60}"#), Some(News::KeepAlive(60)));
        assert_eq!(
            order(
                r#"{"MessageType":"Play","Data":{"ItemIds":["a","b"],"PlayCommand":"PlayNow","StartIndex":1,"StartPositionTicks":50000000}}"#
            ),
            Some(Order::Play { items: vec!["a".into(), "b".into()], at: 1, start: 5.0, how: PlayHow::Now })
        );
        assert_eq!(
            order(r#"{"MessageType":"Playstate","Data":{"Command":"Seek","SeekPositionTicks":600000000}}"#),
            Some(Order::Seek(60.0))
        );
        let general = |name: &str, arguments: &str| {
            order(&format!(r#"{{"MessageType":"GeneralCommand","Data":{{"Name":"{name}","Arguments":{arguments}}}}}"#))
        };
        assert_eq!(general("SetVolume", r#"{"Volume":"140"}"#), Some(Order::Volume(100.0)));
        assert_eq!(general("SetSubtitleStreamIndex", r#"{"Index":"-1"}"#), Some(Order::Subtitle(None)));
        assert_eq!(general("SetRepeatMode", r#"{"RepeatMode":"RepeatAll"}"#), Some(Order::Repeat(Repeating::All)));
        assert_eq!(general("SetVolume", "null"), None);
        assert_eq!(general("TakeScreenshot", "{}"), None);
        assert_eq!(order(r#"{"MessageType":"Play","Data":{"ItemIds":[],"PlayCommand":"PlayNow"}}"#), None);
        assert_eq!(read("hello"), None);
        let changed = r#"{"MessageType":"UserDataChanged","Data":{"UserDataList":[{"ItemId":"x","Played":true},{"Played":true}]}}"#;
        let Some(News::UserData(list)) = read(changed) else { panic!("no news") };
        assert_eq!((list.len(), list[0].0.as_str(), list[0].1.played), (1, "x", true));
    }
}
