//! Bringing the store up to date with a server.
//!
//! The first sync of a library pages through all of it and can stop and carry on at any page.
//! After that, a sync asks only for what was saved since the last one. Deletions don't show up in
//! such a delta, so when the totals disagree the ids alone are compared.

use crate::{CacheError, Store, SyncState};
use jellyvision_api::{Client, Item, ItemQuery};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PAGE: usize = 300;
const ID_PAGE: usize = 5000;
/// Clocks differ between this computer and the server; asking twice about a few minutes is free.
const OVERLAP: Duration = Duration::from_secs(10 * 60);

/// What of a library is kept whole. Seasons and episodes load with their series' page.
pub fn kinds_for(collection_type: Option<&str>) -> Option<&'static str> {
    match collection_type {
        Some("movies") => Some("Movie"),
        Some("tvshows") => Some("Series"),
        Some("boxsets") => Some("BoxSet"),
        Some("playlists") => Some("Playlist"),
        Some("homevideos" | "photos") => Some("Video,Photo,PhotoAlbum"),
        Some("books") => Some("Book,AudioBook"),
        Some("musicvideos") => Some("MusicVideo"),
        Some("music") => Some("MusicAlbum,Audio"),
        None => Some("Movie,Series,Video,Photo,PhotoAlbum,Book,AudioBook"),
        _ => None,
    }
}

/// Runs a database call where it may block.
pub async fn blocking<T: Send + 'static>(
    store: &Arc<Store>,
    f: impl FnOnce(&Store) -> Result<T, CacheError> + Send + 'static,
) -> Result<T, CacheError> {
    let store = store.clone();
    match tokio::task::spawn_blocking(move || f(&store)).await {
        Ok(result) => result,
        Err(e) => match e.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The program is closing, and this task is about to be dropped as well.
            Err(_) => std::future::pending().await,
        },
    }
}

/// Syncs `library` and calls `progress` whenever stored items changed. Returns whether any did.
pub async fn library(
    store: &Arc<Store>,
    client: &Client,
    library: &Item,
    mut progress: impl FnMut(),
) -> Result<bool, CacheError> {
    let Some(kinds) = kinds_for(library.collection_type.as_deref()) else { return Ok(false) };
    let id = library.id.clone();
    let started = iso8601(SystemTime::now() - OVERLAP);
    let state = {
        let id = id.clone();
        blocking(store, move |s| s.sync_state(&id)).await?
    };
    let mut changed = false;

    let total = if state.complete {
        let since = state.cursor.as_deref();
        let metadata = ItemQuery { changed_since: since, ..query(&id, kinds) };
        let watched = ItemQuery { user_changed_since: since, ..query(&id, kinds) };
        for delta in [metadata, watched] {
            changed |= pages(store, client, &id, delta, 0, None, &mut progress).await?.0;
        }
        client.items(&ItemQuery { limit: 0, ids_only: true, ..query(&id, kinds) }).await?.total_record_count
    } else {
        // Changes made while a first load runs are picked up by asking from when it began.
        let cursor = state.cursor.clone().unwrap_or_else(|| started.clone());
        let (any, total) =
            pages(store, client, &id, query(&id, kinds), state.loaded, Some(&cursor), &mut progress).await?;
        changed |= any;
        total
    };

    let stored = {
        let id = id.clone();
        blocking(store, move |s| s.count(&id)).await?
    };
    if stored != total {
        changed |= reconcile(store, client, &id, kinds).await?;
        progress();
    }
    if library.collection_type.as_deref() == Some("music") {
        changed |= artists(store, client, &id, changed).await?;
        progress();
    }
    let cursor = if state.complete { started } else { state.cursor.unwrap_or(started) };
    let done = SyncState { cursor: Some(cursor), loaded: total, complete: true };
    blocking(store, move |s| s.set_sync_state(&id, &done)).await?;
    Ok(changed)
}

/// The server has no list of what changed among artists, so they come whole, but only when
/// something in the library did.
async fn artists(store: &Arc<Store>, client: &Client, library: &str, changed: bool) -> Result<bool, CacheError> {
    let name = crate::artists_of(library);
    let known = {
        let name = name.clone();
        blocking(store, move |s| s.count(&name)).await?
    };
    if known > 0 && !changed {
        return Ok(false);
    }
    let all = client.album_artists(library).await?;
    blocking(store, move |s| {
        s.put(&all, Some(&name))?;
        s.retain(&name, &all.into_iter().map(|a| a.id).collect::<Vec<_>>())
    })
    .await?;
    Ok(true)
}

fn query<'a>(library: &'a str, kinds: &'a str) -> ItemQuery<'a> {
    ItemQuery { parent: Some(library), kinds, limit: PAGE, ..Default::default() }
}

/// Stores every page of `q` from `start`. With `resume` set, notes how far it got after each one.
async fn pages(
    store: &Arc<Store>,
    client: &Client,
    library: &str,
    mut q: ItemQuery<'_>,
    start: usize,
    resume: Option<&str>,
    progress: &mut impl FnMut(),
) -> Result<(bool, usize), CacheError> {
    let mut any = false;
    q.start = start;
    loop {
        let page = client.items(&q).await?;
        let (count, total) = (page.items.len(), page.total_record_count);
        q.start += count;
        if count > 0 {
            let (id, items, at) = (library.to_owned(), page.items, q.start);
            let resume = resume.map(str::to_owned);
            blocking(store, move |s| {
                s.put(&items, Some(&id))?;
                match resume {
                    Some(cursor) => {
                        s.set_sync_state(&id, &SyncState { cursor: Some(cursor), loaded: at, complete: false })
                    }
                    None => Ok(()),
                }
            })
            .await?;
            any = true;
            progress();
        }
        if count == 0 || q.start >= total {
            return Ok((any, total));
        }
    }
}

/// Compares ids with the server: forgets what it no longer has, fetches what was missed.
async fn reconcile(store: &Arc<Store>, client: &Client, library: &str, kinds: &str) -> Result<bool, CacheError> {
    let mut ids = Vec::new();
    loop {
        let q = ItemQuery { start: ids.len(), limit: ID_PAGE, ids_only: true, ..query(library, kinds) };
        let page = client.items(&q).await?;
        let count = page.items.len();
        ids.extend(page.items.into_iter().map(|i| i.id));
        if count == 0 || ids.len() >= page.total_record_count {
            break;
        }
    }
    let (id, expected) = (library.to_owned(), ids.len());
    let (removed, stored) = blocking(store, move |s| Ok((s.retain(&id, &ids)?, s.count(&id)?))).await?;
    if stored < expected {
        // Items added with an old save date never show up in a delta, so load the library again.
        let (any, _) = pages(store, client, library, query(library, kinds), 0, None, &mut || {}).await?;
        return Ok(any || removed > 0);
    }
    Ok(removed > 0)
}

/// `2026-01-31T08:05:09Z`, the form the server's date filters take.
fn iso8601(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days to civil date, after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_the_server_reads_them() {
        let at = |s| iso8601(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_798_199_999), "2026-12-25T11:59:59Z");
    }
}
