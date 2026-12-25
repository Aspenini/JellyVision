//! Everything JellyVision keeps on this computer: library metadata, full-text search, and
//! artwork.
//!
//! [`Store`] is synchronous SQLite and must be called off the UI thread. [`sync`] brings it up to
//! date with a server a page at a time. [`Artwork`] is a size-bounded folder of pictures.

#![forbid(unsafe_code)]

mod artwork;
mod store;
pub mod sync;

pub use artwork::Artwork;
pub use store::{Card, Facets, Filter, Music, Part, PendingMark, Sort, Store, SyncState, View, artists_of};

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("The local library couldn't be read or saved: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("The local library couldn't be read or saved: {0}")]
    Io(#[from] std::io::Error),
    #[error("A saved entry couldn't be read: {0}")]
    Entry(#[from] serde_json::Error),
    #[error(transparent)]
    Api(#[from] jellyvision_api::ApiError),
}
