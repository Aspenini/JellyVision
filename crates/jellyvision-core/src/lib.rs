//! JellyVision's logic, without its looks: settings, the signed-in account, and the background
//! engine that keeps cached pages and the server in step.
//!
//! The UI sends a [`Command`] and carries on; answers arrive as [`Event`]s. Nothing here draws,
//! and nothing here is ever waited for by the UI thread.

#![forbid(unsafe_code)]

mod art;
mod books;
mod config;
mod engine;
mod manage;
mod relay;

pub use books::{BookError, Leaf, Place, Sheet};
pub use config::{Account, Config, Dirs, Picture, Quality, SecretStore, ThemeName};
pub use engine::{
    AddTo, Channel, Command, Conversion, Detail, Engine, Event, Gather, Guide, HomeRow, HomeRowKind, Moment, Network,
    Offer, Password, Playback, PlaylistEdit, Record, Show, SignInError, Steer, Subtitle, Tick, TickKind, Trouble, Want,
    shows_latest,
};
pub use jellyvision_api::{self as api, ImageKind, ImageRef, Item, ItemKind};
pub use jellyvision_books::{self as reading, Book};
pub use jellyvision_cache::{Card, Facets, Filter, Music, Part, Sort, View};
pub use manage::{Deed, Overview, Seen, Topic};
