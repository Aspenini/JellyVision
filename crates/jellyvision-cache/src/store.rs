use crate::CacheError;
use jellyvision_api::{Item, ItemKind, UserData};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Bump when a table changes shape. The store is only a cache, so an old one is rebuilt rather
/// than migrated.
const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
CREATE TABLE items (
    rowid        INTEGER PRIMARY KEY,
    id           TEXT NOT NULL UNIQUE,
    library      TEXT,
    kind         TEXT NOT NULL,
    name         TEXT NOT NULL,
    sort_name    TEXT NOT NULL,
    series_id    TEXT,
    season_id    TEXT,
    season_no    INTEGER,
    episode_no   INTEGER,
    year         INTEGER,
    rating       REAL,
    created      TEXT,
    favorite     INTEGER NOT NULL,
    played       INTEGER NOT NULL,
    json         TEXT NOT NULL
);
CREATE INDEX items_library_name ON items(library, sort_name);
CREATE INDEX items_library_created ON items(library, created);
CREATE INDEX items_series ON items(series_id, kind, season_no, episode_no);

CREATE VIRTUAL TABLE items_fts USING fts5(
    name, series, genres, overview, tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);
CREATE TRIGGER items_gone AFTER DELETE ON items BEGIN
    DELETE FROM items_fts WHERE rowid = old.rowid;
END;

-- Ordered lists the server decides: home rows, similar titles, library views.
CREATE TABLE lists (name TEXT PRIMARY KEY, ids TEXT NOT NULL);
CREATE TABLE sync (library TEXT PRIMARY KEY, cursor TEXT, loaded INTEGER NOT NULL, complete INTEGER NOT NULL);
-- Marks made while the server was away, one per item and kind: the last one wins.
CREATE TABLE marks (item TEXT NOT NULL, mark TEXT NOT NULL, value INTEGER NOT NULL, PRIMARY KEY (item, mark));
";

/// The columns a poster needs, read without parsing the whole entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub year: Option<i32>,
    pub kind: ItemKind,
    pub poster: Option<String>,
    pub favorite: bool,
    pub played: bool,
    pub unplayed: Option<i32>,
    pub progress: f32,
    /// What it is sorted under, which isn't always what its name starts with.
    pub letter: Option<char>,
    /// Only songs and albums have one.
    pub music: Option<Box<Music>>,
}

/// What a line about a song or an album says besides its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Music {
    pub artist: String,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub album_cover: Option<String>,
    pub ticks: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    #[default]
    Name,
    Added,
    Year,
    Rating,
    Length,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    #[default]
    All,
    Unwatched,
    Watched,
    /// Begun and not finished.
    Started,
    Favorites,
}

/// What to look through. Most libraries only have titles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Part {
    #[default]
    Titles,
    Artists,
    Songs,
    Photos,
    Videos,
    /// Of photos.
    Albums,
    Books,
    AudioBooks,
}

impl Part {
    fn kinds(self) -> &'static str {
        match self {
            // Episodes and seasons live in the same table but belong to their series' page.
            Self::Titles => "kind NOT IN ('Season', 'Episode', 'Audio', 'PhotoAlbum')",
            Self::Artists => "kind = 'MusicArtist'",
            Self::Songs => "kind = 'Audio'",
            Self::Photos => "kind = 'Photo'",
            Self::Videos => "kind = 'Video'",
            Self::Albums => "kind = 'PhotoAlbum'",
            Self::Books => "kind = 'Book'",
            Self::AudioBooks => "kind = 'AudioBook'",
        }
    }
}

/// The name an own list of a library's artists goes by: the server doesn't count them as items.
pub fn artists_of(library: &str) -> String {
    format!("{library}/artists")
}

/// What of a library to show, and in what order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct View {
    pub part: Part,
    pub sort: Sort,
    /// The other way round than usual, which is A to Z, and newest, best and longest first.
    pub reversed: bool,
    pub filter: Filter,
    pub genre: Option<String>,
    /// Its first year.
    pub decade: Option<i32>,
    pub age_rating: Option<String>,
    pub studio: Option<String>,
}

/// What there is in a library to narrow it down by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    pub genres: Vec<String>,
    pub decades: Vec<i32>,
    pub age_ratings: Vec<String>,
    /// Those with the most titles. There can be thousands.
    pub studios: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncState {
    /// Server time up to which changes are known; what the next incremental sync asks from.
    pub cursor: Option<String>,
    /// How many items a first load that was cut short had already stored.
    pub loaded: usize,
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingMark {
    Favorite,
    Played,
}

impl PendingMark {
    fn as_str(self) -> &'static str {
        match self {
            Self::Favorite => "favorite",
            Self::Played => "played",
        }
    }
}

/// One user's copy of one server's library.
///
/// Reads and writes use separate connections: with write-ahead logging a page of the grid never
/// waits for a sync that is storing thousands of items.
pub struct Store {
    write: Mutex<Connection>,
    read: Mutex<Connection>,
    /// Marks the server has just taken. Answers it gave before can still arrive.
    sent: Mutex<Vec<(Instant, String, PendingMark, bool)>>,
}

/// How long an answer from the server can take, so how long a mark beats what it says.
const SETTLING: Duration = Duration::from_secs(15);

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    // Losing the last seconds of a cache to a power cut is fine; an fsync per write isn't.
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.pragma_update(None, "cache_size", -8192)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut write = open(path)?;
        let version: i64 = write.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            let tx = write.transaction()?;
            tx.execute_batch(
                "DROP TABLE IF EXISTS items; DROP TABLE IF EXISTS items_fts; DROP TABLE IF EXISTS lists;
                 DROP TABLE IF EXISTS sync; DROP TABLE IF EXISTS marks;",
            )?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Self { read: Mutex::new(open(path)?), write: Mutex::new(write), sent: Mutex::default() })
    }

    fn reader(&self) -> MutexGuard<'_, Connection> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn writer(&self) -> MutexGuard<'_, Connection> {
        self.write.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stores `items`, replacing older copies. `library` is the library they were listed in; an
    /// item that arrives without one (from a home row, say) keeps the library it is known by.
    pub fn put(&self, items: &[Item], library: Option<&str>) -> Result<(), CacheError> {
        let marks = self.fresh_marks()?;
        self.write(items, library, &marks)
    }

    fn write(
        &self,
        items: &[Item],
        library: Option<&str>,
        marks: &[(String, PendingMark, bool)],
    ) -> Result<(), CacheError> {
        let mut db = self.writer();
        let tx = db.transaction()?;
        {
            let mut old = tx.prepare_cached("SELECT rowid, json FROM items WHERE id = ?1")?;
            let mut put = tx.prepare_cached(
                "INSERT INTO items (id, library, kind, name, sort_name, series_id, season_id, season_no,
                     episode_no, year, rating, created, favorite, played, json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(id) DO UPDATE SET
                     library = coalesce(excluded.library, library), kind = excluded.kind,
                     name = excluded.name, sort_name = excluded.sort_name,
                     series_id = excluded.series_id, season_id = excluded.season_id,
                     season_no = excluded.season_no, episode_no = excluded.episode_no,
                     year = excluded.year, rating = excluded.rating,
                     created = coalesce(excluded.created, created), favorite = excluded.favorite,
                     played = excluded.played, json = excluded.json
                 RETURNING rowid",
            )?;
            let mut place = tx.prepare_cached("SELECT value FROM marks WHERE item = ?1 AND mark = 'position'")?;
            let mut unindex = tx.prepare_cached("DELETE FROM items_fts WHERE rowid = ?1")?;
            let mut index = tx.prepare_cached(
                "INSERT INTO items_fts (rowid, name, series, genres, overview) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for item in items.iter().filter(|i| !i.id.is_empty()) {
                let before: Option<(i64, String)> =
                    old.query_row([&item.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                let before = match before {
                    Some((row, json)) => Some((row, serde_json::from_str::<Item>(&json)?)),
                    None => None,
                };
                // First, for what else is known about that place to be kept with it.
                let queued: Option<i64> = place.query_row([&item.id], |r| r.get(0)).optional()?;
                let known = queued.map(|ticks| {
                    let mut item = item.clone();
                    item.user_data.playback_position_ticks = ticks;
                    item
                });
                let mut merged = keep_details(known.as_ref().unwrap_or(item), before.as_ref().map(|(_, i)| i));
                for (_, mark, on) in marks.iter().filter(|m| m.0 == item.id) {
                    match mark {
                        PendingMark::Favorite => merged.user_data.is_favorite = *on,
                        PendingMark::Played => merged.user_data.played = *on,
                    }
                }
                let (season, episode) = numbers(&merged);
                let rowid: i64 = put.query_row(
                    params![
                        merged.id,
                        library,
                        merged.kind.as_str(),
                        merged.name,
                        sort_name(&merged),
                        merged.series_id,
                        merged.season_id,
                        season,
                        episode,
                        merged.production_year,
                        merged.community_rating,
                        merged.date_created,
                        merged.user_data.is_favorite,
                        merged.user_data.played,
                        serde_json::to_string(&merged)?,
                    ],
                    |r| r.get(0),
                )?;
                // Most updates are watched state: leave the index alone unless its words changed.
                let stale = before.as_ref().is_none_or(|(_, b)| {
                    b.name != merged.name
                        || b.series_name != merged.series_name
                        || b.genres != merged.genres
                        || b.overview != merged.overview
                });
                // A film's extras are found on its page, not between the films.
                let extra = merged.extra_type.is_some() || merged.kind == ItemKind::Trailer;
                if stale && merged.kind != ItemKind::Season && !extra {
                    if before.is_some() {
                        unindex.execute([rowid])?;
                    }
                    index.execute(params![
                        rowid,
                        merged.name,
                        merged.series_name,
                        merged.genres.join(" "),
                        merged.overview
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn item(&self, id: &str) -> Result<Option<Item>, CacheError> {
        let db = self.reader();
        let json: Option<String> =
            db.prepare_cached("SELECT json FROM items WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
        Ok(json.map(|j| serde_json::from_str(&j)).transpose()?)
    }

    /// A library as posters, in order.
    pub fn cards(&self, library: &str, view: &View) -> Result<Vec<Card>, CacheError> {
        let (key, down) = match view.sort {
            Sort::Name => ("sort_name", false),
            Sort::Added => ("created", true),
            Sort::Year => ("year", true),
            Sort::Rating => ("rating", true),
            Sort::Length => ("json_extract(json, '$.RunTimeTicks')", true),
        };
        let kinds = view.part.kinds();
        let library = if view.part == Part::Artists { artists_of(library) } else { library.to_owned() };
        let direction = if down != view.reversed { "DESC" } else { "ASC" };
        let only = match view.filter {
            Filter::All => "",
            Filter::Unwatched => "AND played = 0",
            Filter::Watched => "AND played = 1",
            Filter::Started => "AND played = 0 AND json_extract(json, '$.UserData.PlaybackPositionTicks') > 0",
            Filter::Favorites => "AND favorite = 1",
        };
        // Photos are many to a year.
        let then = match view.sort {
            Sort::Year => format!("json_extract(json, '$.PremiereDate') {direction},"),
            _ => String::new(),
        };
        // Those that don't say go last, whichever way it is sorted.
        let sql = format!(
            "SELECT {CARD} FROM items WHERE library = ?1 AND {kinds} {only}
             AND (?2 IS NULL OR EXISTS (SELECT 1 FROM json_each(items.json, '$.Genres') WHERE value = ?2))
             AND (?3 IS NULL OR year BETWEEN ?3 AND ?3 + 9)
             AND (?4 IS NULL OR json_extract(json, '$.OfficialRating') = ?4)
             AND (?5 IS NULL OR EXISTS (SELECT 1 FROM json_each(items.json, '$.Studios')
                  WHERE value ->> '$.Name' = ?5))
             ORDER BY {key} IS NULL, {key} {direction}, {then} sort_name"
        );
        let db = self.reader();
        let mut query = db.prepare_cached(&sql)?;
        let cards = query.query_map(params![library, view.genre, view.decade, view.age_rating, view.studio], card)?;
        Ok(cards.collect::<Result<_, _>>()?)
    }

    pub fn facets(&self, library: &str) -> Result<Facets, CacheError> {
        fn all<T: rusqlite::types::FromSql>(db: &Connection, sql: &str, library: &str) -> rusqlite::Result<Vec<T>> {
            db.prepare_cached(sql)?.query_map([library], |r| r.get(0))?.collect()
        }
        let db = self.reader();
        let titles = format!("library = ?1 AND {}", Part::Titles.kinds());
        let of_titles = |what: &str, order: &str| {
            format!("SELECT DISTINCT {what} AS x FROM items WHERE {titles} AND x IS NOT NULL ORDER BY x {order}")
        };
        let genres = format!(
            "SELECT DISTINCT genre.value AS x FROM items, json_each(items.json, '$.Genres') AS genre
             WHERE {titles} ORDER BY x"
        );
        let studios = format!(
            "SELECT x FROM (SELECT studio.value ->> '$.Name' AS x, count(*) AS n
                 FROM items, json_each(items.json, '$.Studios') AS studio
                 WHERE {titles} GROUP BY x ORDER BY n DESC, x LIMIT 60) WHERE x IS NOT NULL ORDER BY x"
        );
        Ok(Facets {
            studios: all(&db, &studios, library)?,
            genres: all(&db, &genres, library)?,
            decades: all(&db, &of_titles("year / 10 * 10", "DESC"), library)?,
            age_ratings: all(&db, &of_titles("json_extract(json, '$.OfficialRating')", ""), library)?,
        })
    }

    /// A series' seasons or episodes, in order.
    pub fn children(&self, series: &str, kind: ItemKind) -> Result<Vec<Item>, CacheError> {
        let db = self.reader();
        let mut query = db.prepare_cached(
            "SELECT json FROM items WHERE series_id = ?1 AND kind = ?2 ORDER BY season_no, episode_no",
        )?;
        entries(query.query_map(params![series, kind.as_str()], |r| r.get(0))?)
    }

    /// Forgets a series' stored children that `keep` no longer lists.
    pub fn retain_children(&self, series: &str, kind: ItemKind, keep: &[Item]) -> Result<(), CacheError> {
        let ids: Vec<&str> = keep.iter().map(|i| i.id.as_str()).collect();
        self.writer().execute(
            "DELETE FROM items WHERE series_id = ?1 AND kind = ?2
             AND id NOT IN (SELECT value FROM json_each(?3))",
            params![series, kind.as_str(), serde_json::to_string(&ids)?],
        )?;
        Ok(())
    }

    /// Full-text search: every word must match, the last ones as prefixes, titles first.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<Item>, CacheError> {
        let Some(query) = fts_query(text) else { return Ok(Vec::new()) };
        let db = self.reader();
        let mut statement = db.prepare_cached(
            "SELECT items.json FROM items_fts JOIN items ON items.rowid = items_fts.rowid
             WHERE items_fts MATCH ?1
             ORDER BY bm25(items_fts, 12.0, 4.0, 2.0, 1.0) + (kind = 'Episode') * 3.0 LIMIT ?2",
        )?;
        entries(statement.query_map(params![query, limit as i64], |r| r.get(0))?)
    }

    // ---- Lists ----

    pub fn put_list(&self, name: &str, items: &[Item]) -> Result<(), CacheError> {
        self.put(items, None)?;
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        self.writer().execute(
            "INSERT INTO lists (name, ids) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET ids = excluded.ids",
            params![name, serde_json::to_string(&ids)?],
        )?;
        Ok(())
    }

    /// `None` when the list was never stored, as opposed to being empty.
    pub fn list(&self, name: &str) -> Result<Option<Vec<Item>>, CacheError> {
        let db = self.reader();
        let ids: Option<String> =
            db.query_row("SELECT ids FROM lists WHERE name = ?1", [name], |r| r.get(0)).optional()?;
        let Some(ids) = ids else { return Ok(None) };
        let mut query = db.prepare_cached(
            "SELECT items.json FROM json_each(?1) AS wanted JOIN items ON items.id = wanted.value ORDER BY wanted.key",
        )?;
        entries(query.query_map([ids], |r| r.get(0))?).map(Some)
    }

    // ---- Sync bookkeeping ----

    pub fn sync_state(&self, library: &str) -> Result<SyncState, CacheError> {
        let state = self
            .reader()
            .query_row("SELECT cursor, loaded, complete FROM sync WHERE library = ?1", [library], |r| {
                Ok(SyncState { cursor: r.get(0)?, loaded: r.get::<_, i64>(1)? as usize, complete: r.get(2)? })
            })
            .optional()?;
        Ok(state.unwrap_or_default())
    }

    pub fn set_sync_state(&self, library: &str, state: &SyncState) -> Result<(), CacheError> {
        self.writer().execute(
            "INSERT INTO sync (library, cursor, loaded, complete) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(library) DO UPDATE SET cursor = excluded.cursor, loaded = excluded.loaded,
                 complete = excluded.complete",
            params![library, state.cursor, state.loaded as i64, state.complete],
        )?;
        Ok(())
    }

    pub fn count(&self, library: &str) -> Result<usize, CacheError> {
        let n: i64 =
            self.reader().query_row("SELECT count(*) FROM items WHERE library = ?1", [library], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// Forgets the items of `library` that `keep` no longer lists; returns how many.
    pub fn retain(&self, library: &str, keep: &[String]) -> Result<usize, CacheError> {
        Ok(self.writer().execute(
            "DELETE FROM items WHERE library = ?1 AND id NOT IN (SELECT value FROM json_each(?2))",
            params![library, serde_json::to_string(keep)?],
        )?)
    }

    // ---- The user's marks ----

    /// Changes an item's watched state or favourite here, before the server has heard of it.
    pub fn update_user_data(&self, id: &str, change: impl FnOnce(&mut UserData)) -> Result<Option<Item>, CacheError> {
        let Some(mut item) = self.item(id)? else { return Ok(None) };
        change(&mut item.user_data);
        self.write(std::slice::from_ref(&item), None, &[])?;
        Ok(Some(item))
    }

    pub fn queue_mark(&self, item: &str, mark: PendingMark, value: bool) -> Result<(), CacheError> {
        self.writer().execute(
            "INSERT INTO marks (item, mark, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(item, mark) DO UPDATE SET value = excluded.value",
            params![item, mark.as_str(), value],
        )?;
        if mark == PendingMark::Played {
            // Either way there is no place to go on from any more.
            self.writer().execute("DELETE FROM marks WHERE item = ?1 AND mark = 'position'", [item])?;
        }
        Ok(())
    }

    /// How far somebody has come in a book, for the server to hear of.
    pub fn queue_position(&self, item: &str, ticks: i64) -> Result<(), CacheError> {
        self.writer().execute(
            "INSERT INTO marks (item, mark, value) VALUES (?1, 'position', ?2)
             ON CONFLICT(item, mark) DO UPDATE SET value = excluded.value",
            params![item, ticks],
        )?;
        Ok(())
    }

    pub fn queued_positions(&self) -> Result<Vec<(String, i64)>, CacheError> {
        let db = self.reader();
        let mut query = db.prepare_cached("SELECT item, value FROM marks WHERE mark = 'position'")?;
        Ok(query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
    }

    pub fn unqueue_position(&self, item: &str, ticks: i64) -> Result<(), CacheError> {
        self.writer()
            .execute("DELETE FROM marks WHERE item = ?1 AND mark = 'position' AND value = ?2", params![item, ticks])?;
        Ok(())
    }

    pub fn queued_marks(&self) -> Result<Vec<(String, PendingMark, bool)>, CacheError> {
        let db = self.reader();
        let mut query = db.prepare_cached("SELECT item, mark, value FROM marks WHERE mark <> 'position'")?;
        let marks = query
            .query_map([], |r| {
                let mark: String = r.get(1)?;
                let mark = if mark == "favorite" { PendingMark::Favorite } else { PendingMark::Played };
                Ok((r.get(0)?, mark, r.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(marks)
    }

    /// What the user has marked that an answer from the server may not know of yet.
    fn fresh_marks(&self) -> Result<Vec<(String, PendingMark, bool)>, CacheError> {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.retain(|s| s.0.elapsed() < SETTLING);
        let mut marks: Vec<_> = sent.iter().map(|s| (s.1.clone(), s.2, s.3)).collect();
        // Last, as they are newer.
        marks.extend(self.queued_marks()?);
        Ok(marks)
    }

    /// Drops a sent mark, unless the user changed it again while it was on its way.
    pub fn unqueue_mark(&self, item: &str, mark: PendingMark, value: bool) -> Result<(), CacheError> {
        self.writer().execute(
            "DELETE FROM marks WHERE item = ?1 AND mark = ?2 AND value = ?3",
            params![item, mark.as_str(), value],
        )?;
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.push((Instant::now(), item.into(), mark, value));
        Ok(())
    }
}

const CARD: &str = "id, name, year, kind, json ->> '$.ImageTags.Primary', favorite, played,
    json ->> '$.UserData.UnplayedItemCount', json ->> '$.UserData.PlayedPercentage',
    CASE WHEN kind IN ('Audio', 'MusicAlbum') THEN json ->> '$.Artists' END,
    CASE WHEN kind IN ('Audio', 'MusicAlbum') THEN json ->> '$.AlbumArtist' END,
    CASE WHEN kind = 'Audio' THEN json ->> '$.Album' END,
    CASE WHEN kind = 'Audio' THEN json ->> '$.AlbumId' END,
    CASE WHEN kind = 'Audio' THEN json ->> '$.AlbumPrimaryImageTag' END,
    CASE WHEN kind IN ('Audio', 'MusicAlbum') THEN json ->> '$.RunTimeTicks' END, substr(sort_name, 1, 1)";

fn card(r: &Row<'_>) -> rusqlite::Result<Card> {
    let played = r.get(6)?;
    let percent: Option<f64> = r.get(8)?;
    let kind = ItemKind::parse(r.get_ref(3)?.as_str()?);
    let music = matches!(kind, ItemKind::Audio | ItemKind::MusicAlbum).then(|| -> rusqlite::Result<_> {
        let artists: Option<String> = r.get(9)?;
        let artists: Vec<String> = artists.and_then(|a| serde_json::from_str(&a).ok()).unwrap_or_default();
        let of_album: Option<String> = r.get(10)?;
        // An album goes under one name; a song says everybody who is on it.
        let artist = match of_album {
            Some(artist) if kind == ItemKind::MusicAlbum || artists.is_empty() => artist,
            _ => artists.join(", "),
        };
        Ok(Box::new(Music {
            artist,
            album: r.get(11)?,
            album_id: r.get(12)?,
            album_cover: r.get(13)?,
            ticks: r.get(14)?,
        }))
    });
    let first: Option<String> = r.get(15)?;
    Ok(Card {
        letter: first.and_then(|f| f.chars().next()),
        id: r.get(0)?,
        name: r.get(1)?,
        year: r.get(2)?,
        kind,
        music: music.transpose()?,
        poster: r.get(4)?,
        favorite: r.get(5)?,
        played,
        unplayed: r.get(7)?,
        progress: if played { 0.0 } else { (percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32 },
    })
}

fn entries(rows: impl Iterator<Item = rusqlite::Result<String>>) -> Result<Vec<Item>, CacheError> {
    rows.map(|json| Ok(serde_json::from_str(&json?)?)).collect()
}

fn sort_name(item: &Item) -> String {
    item.sort_name.as_deref().unwrap_or(&item.name).to_lowercase()
}

/// `(season, episode)`; a season is numbered by its own index. Specials (season 0) go last.
fn numbers(item: &Item) -> (Option<i32>, Option<i32>) {
    let last = |n: Option<i32>| n.map(|n| if n == 0 { i32::MAX } else { n });
    match item.kind {
        ItemKind::Season => (last(item.index_number), None),
        _ => (last(item.parent_index_number), item.index_number),
    }
}

/// Lists leave out what only a detail page asks for. An update from a list must not blank it.
fn keep_details(new: &Item, old: Option<&Item>) -> Item {
    let mut item = new.clone();
    // It can be in many playlists, and in one more than once.
    item.playlist_item_id = None;
    if let Some(old) = old {
        if item.people.is_empty() {
            item.people.clone_from(&old.people);
        }
        if item.taglines.is_empty() {
            item.taglines.clone_from(&old.taglines);
        }
        if item.media_sources.is_empty() {
            item.media_sources.clone_from(&old.media_sources);
        }
        if item.trickplay.is_empty() {
            item.trickplay.clone_from(&old.trickplay);
        }
        if item.remote_trailers.is_empty() {
            item.remote_trailers.clone_from(&old.remote_trailers);
        }
        // The server doesn't know how long a book is.
        let (now, before) = (&mut item.user_data, &old.user_data);
        if item.kind == ItemKind::Book
            && now.played_percentage.is_none()
            && now.playback_position_ticks == before.playback_position_ticks
        {
            now.played_percentage = before.played_percentage;
        }
        if item.extra_type.is_none() {
            item.extra_type.clone_from(&old.extra_type);
        }
        if item.chapters.is_empty() {
            item.chapters.clone_from(&old.chapters);
        }
    }
    item
}

/// Turns typed text into an FTS5 query. Each word is quoted, so nothing typed is ever syntax.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> =
        text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, name: &str) -> Item {
        Item { id: id.into(), name: name.into(), kind: ItemKind::Movie, ..Default::default() }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("library.db")).unwrap();
        (dir, store)
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn a_place_in_a_book_is_kept_until_the_server_has_it() {
        let (_dir, s) = store();
        let book = Item { kind: ItemKind::Book, ..item("1", "Tides") };
        s.put(std::slice::from_ref(&book), Some("b")).unwrap();
        s.queue_position("1", 500).unwrap();
        s.update_user_data("1", |d| (d.playback_position_ticks, d.played_percentage) = (500, Some(40.0))).unwrap();
        // A list from a server that hasn't heard, and doesn't know how long books are.
        s.put(std::slice::from_ref(&book), Some("b")).unwrap();
        let data = || s.item("1").unwrap().unwrap().user_data;
        assert_eq!((data().playback_position_ticks, data().played_percentage), (500, Some(40.0)));
        assert_eq!(s.queued_positions().unwrap(), [("1".into(), 500)]);
        assert!(s.queued_marks().unwrap().is_empty());
        s.unqueue_position("1", 400).unwrap();
        assert_eq!(s.queued_positions().unwrap().len(), 1, "that was an older place");
        s.queue_mark("1", PendingMark::Played, true).unwrap();
        assert!(s.queued_positions().unwrap().is_empty());
    }

    #[test]
    fn photos_come_in_the_order_they_were_taken() {
        let (_dir, s) = store();
        let of = |id: &str, kind, taken: &str| Item {
            kind,
            production_year: Some(2025),
            premiere_date: Some(taken.into()),
            ..item(id, id)
        };
        let all = [
            of("a", ItemKind::Photo, "2025-03-01T10:00:00.0000000Z"),
            of("b", ItemKind::Photo, "2025-07-01T10:00:00.0000000Z"),
            of("c", ItemKind::Video, "2025-05-01T10:00:00.0000000Z"),
            of("d", ItemKind::PhotoAlbum, "2025-01-01T10:00:00.0000000Z"),
        ];
        s.put(&all, Some("p")).unwrap();
        let ids = |part, reversed| {
            let cards = s.cards("p", &View { part, sort: Sort::Year, reversed, ..View::default() }).unwrap();
            cards.into_iter().map(|c| c.id).collect::<String>()
        };
        assert_eq!(ids(Part::Titles, false), "bca");
        assert_eq!(ids(Part::Titles, true), "acb");
        assert_eq!([Part::Photos, Part::Videos, Part::Albums].map(|p| ids(p, false)), ["ba", "c", "d"]);
    }

    #[test]
    fn a_mark_outlasts_answers_from_before_it() {
        let (_dir, s) = store();
        let old = item("1", "Alien");
        let loved = || s.item("1").unwrap().unwrap().user_data.is_favorite;
        s.put(std::slice::from_ref(&old), None).unwrap();
        s.queue_mark("1", PendingMark::Favorite, true).unwrap();
        s.put(std::slice::from_ref(&old), None).unwrap();
        assert!(loved(), "not sent yet");
        s.unqueue_mark("1", PendingMark::Favorite, true).unwrap();
        s.put(std::slice::from_ref(&old), None).unwrap();
        assert!(loved(), "sent, but this answer is older");
        s.queue_mark("1", PendingMark::Favorite, false).unwrap();
        s.put(std::slice::from_ref(&old), None).unwrap();
        assert!(!loved(), "the last word counts");
    }

    #[test]
    fn search_matches_prefixes_accents_and_ranks_titles_first() {
        let (_dir, s) = store();
        let mut overview = item("1", "Other");
        overview.overview = Some("A film about Amélie".into());
        s.put(&[overview, item("2", "Amélie"), item("3", "Alien")], Some("lib")).unwrap();
        assert_eq!(names(&s.search("ameli", 10).unwrap()), ["Amélie", "Other"]);
        assert!(s.search("alien amelie", 10).unwrap().is_empty());
        for odd in ["\"", "a* OR", "NEAR(", "(", "", "-", "name:x"] {
            s.search(odd, 10).unwrap();
        }
    }

    #[test]
    fn renaming_and_deleting_keep_the_search_index_in_step() {
        let (_dir, s) = store();
        s.put(&[item("1", "Before")], Some("lib")).unwrap();
        s.put(&[item("1", "After")], Some("lib")).unwrap();
        assert!(s.search("before", 10).unwrap().is_empty());
        assert_eq!(names(&s.search("after", 10).unwrap()), ["After"]);
        assert_eq!(s.retain("lib", &[]).unwrap(), 1);
        assert!(s.search("after", 10).unwrap().is_empty());
    }

    #[test]
    fn a_list_update_keeps_details_and_the_library() {
        let (_dir, s) = store();
        let mut full = item("1", "Film");
        full.taglines = vec!["In space".into()];
        s.put(&[full], Some("lib")).unwrap();
        s.put(&[item("1", "Film")], None).unwrap();
        assert_eq!(s.item("1").unwrap().unwrap().taglines, ["In space"]);
        assert_eq!(s.cards("lib", &View::default()).unwrap().len(), 1);
    }

    #[test]
    fn cards_sort_and_filter() {
        let (_dir, s) = store();
        let mut a = item("a", "Alpha");
        a.production_year = Some(1990);
        a.user_data.played = true;
        a.genres = vec!["Drama".into(), "Science Fiction".into()];
        a.official_rating = Some("PG".into());
        a.run_time_ticks = Some(100);
        let mut b = item("b", "Beta");
        b.studios = vec![jellyvision_api::Named { name: "Blue Door".into(), ..Default::default() }];
        b.sort_name = Some("beta".into());
        b.genres = vec!["Drama".into()];
        b.run_time_ticks = Some(200);
        b.user_data.playback_position_ticks = 5;
        b.production_year = Some(2020);
        b.user_data.is_favorite = true;
        s.put(&[b, a, item("c", "Gamma")], Some("lib")).unwrap();
        let view = |v: View| -> String { s.cards("lib", &v).unwrap().iter().map(|c| c.id.clone()).collect() };
        let ids = |sort, filter| view(View { sort, filter, ..View::default() });
        assert_eq!(ids(Sort::Name, Filter::All), "abc");
        assert_eq!(ids(Sort::Year, Filter::All), "bac");
        assert_eq!(ids(Sort::Name, Filter::Unwatched), "bc");
        assert_eq!(ids(Sort::Name, Filter::Favorites), "b");
        assert_eq!(ids(Sort::Name, Filter::Started), "b");
        assert_eq!(ids(Sort::Length, Filter::Watched), "a");
        let year = View { sort: Sort::Year, reversed: true, ..View::default() };
        assert_eq!(view(year), "abc", "the one without a year stays last");
        assert_eq!(view(View { reversed: true, ..View::default() }), "cba");
        assert_eq!(view(View { genre: Some("Drama".into()), ..View::default() }), "ab");
        assert_eq!(view(View { genre: Some("Drama".into()), decade: Some(2020), ..View::default() }), "b");
        assert_eq!(view(View { age_rating: Some("PG".into()), ..View::default() }), "a");
        assert_eq!(view(View { studio: Some("Blue Door".into()), ..View::default() }), "b");
        assert_eq!(s.cards("lib", &View::default()).unwrap()[1].letter, Some('b'));
        let facets = Facets {
            genres: vec!["Drama".into(), "Science Fiction".into()],
            decades: vec![2020, 1990],
            age_ratings: vec!["PG".into()],
            studios: vec!["Blue Door".into()],
        };
        assert_eq!(s.facets("lib").unwrap(), facets);
    }

    #[test]
    fn lists_keep_the_servers_order_and_tell_empty_from_unknown() {
        let (_dir, s) = store();
        assert!(s.list("resume").unwrap().is_none());
        s.put_list("resume", &[item("2", "B"), item("1", "A")]).unwrap();
        assert_eq!(names(&s.list("resume").unwrap().unwrap()), ["B", "A"]);
        s.put_list("resume", &[]).unwrap();
        assert_eq!(s.list("resume").unwrap(), Some(vec![]));
    }

    #[test]
    fn specials_come_after_numbered_seasons() {
        let (_dir, s) = store();
        let episode = |id: &str, season, number| Item {
            kind: ItemKind::Episode,
            series_id: Some("show".into()),
            parent_index_number: Some(season),
            index_number: Some(number),
            ..item(id, id)
        };
        s.put(&[episode("s0e1", 0, 1), episode("s2e1", 2, 1), episode("s1e2", 1, 2), episode("s1e1", 1, 1)], None)
            .unwrap();
        assert_eq!(names(&s.children("show", ItemKind::Episode).unwrap()), ["s1e1", "s1e2", "s2e1", "s0e1"]);
    }

    #[test]
    fn a_mark_changed_while_being_sent_stays_queued() {
        let (_dir, s) = store();
        s.queue_mark("1", PendingMark::Played, true).unwrap();
        s.queue_mark("1", PendingMark::Played, false).unwrap();
        s.unqueue_mark("1", PendingMark::Played, true).unwrap();
        assert_eq!(s.queued_marks().unwrap(), [("1".into(), PendingMark::Played, false)]);
    }

    #[test]
    fn the_store_survives_reopening_and_rebuilds_an_old_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        Store::open(&path).unwrap().put(&[item("1", "Kept")], Some("lib")).unwrap();
        assert_eq!(Store::open(&path).unwrap().count("lib").unwrap(), 1);
        Connection::open(&path).unwrap().pragma_update(None, "user_version", 0).unwrap();
        assert_eq!(Store::open(&path).unwrap().count("lib").unwrap(), 0);
    }
}
