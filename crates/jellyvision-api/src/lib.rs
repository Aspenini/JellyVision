//! Typed Jellyfin API client.
//!
//! Every call is a plain future: dropping it cancels the request. Nothing here retries, caches or
//! touches the UI; those are the layers above.

#![forbid(unsafe_code)]

mod client;
mod error;
mod socket;
mod times;
mod types;

pub use client::{Client, Device, Download, ItemQuery, Streams, normalize_server_url};
pub use error::ApiError;
pub use reqwest::Url;
pub use socket::{Button, News, Order, PlayHow, Repeating, Socket};
pub use times::{moment, stamp};
pub use types::*;
