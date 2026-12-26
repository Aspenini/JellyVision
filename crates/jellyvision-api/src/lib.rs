//! Typed Jellyfin API client.
//!
//! Every call is a plain future: dropping it cancels the request. Nothing here retries, caches or
//! touches the UI; those are the layers above.

#![forbid(unsafe_code)]

mod client;
mod error;
mod group;
mod manage;
mod socket;
mod times;
mod types;

pub use client::{Client, Device, Download, ItemQuery, Streams, normalize_server_url};
pub use error::ApiError;
pub use group::{Ask, Group, GroupNews, GroupOrder, GroupQueue, GroupState, GroupWhat, Place};
pub use manage::{
    Converting, Counts, Document, Entry, Folder, Key, KnownDevice, LogFile, Outcome, Package, PackageVersion, Plugin,
    Rating, Repository, ServerInfo, Shelves, Task, Trigger, Visitor,
};
pub use reqwest::Url;
pub use socket::{Button, News, Order, PlayHow, Repeating, Socket};
pub use times::{moment, moment_ms, stamp, stamp_ms};
pub(crate) use types::or_default;
pub use types::*;
