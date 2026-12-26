//! Books on their way from the server to a page that can be looked at.

use bytes::Bytes;
use jellyvision_api::{ApiError, Client};
use jellyvision_books::{Book, Chapter, Page};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use tokio::sync::Semaphore;

/// Books kept on this computer, together. The one just opened stays whatever its size.
const KEPT: u64 = 1 << 30;
/// Read into memory whole, so there has to be an end.
const LARGEST: u64 = 2 << 30;
/// Pages made at once.
const AT_ONCE: usize = 2;

#[derive(Clone, Debug)]
pub enum BookError {
    /// This account may not have files from the server.
    NotAllowed,
    TooLarge,
    /// The server can't be reached, and the book isn't on this computer.
    Offline,
    Api(ApiError),
    Book(jellyvision_books::Error),
}

/// A part of a book to show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Leaf {
    /// A page by number, and how many pixels wide it is wanted.
    Page(usize, u32),
    /// A chapter by number, of a book that is text.
    Chapter(usize),
    /// A picture in such a book.
    Picture(String),
}

pub enum Sheet {
    /// A picture in one of the usual formats.
    Picture(Vec<u8>),
    /// Width, height, and four bytes for each pixel.
    Pixels(u32, u32, Vec<u8>),
    Chapter(Chapter),
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Picture(_) => "Picture(..)",
            Self::Pixels(..) => "Pixels(..)",
            Self::Chapter(_) => "Chapter(..)",
        })
    }
}

/// How far somebody has come.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub item: String,
    /// As Jellyfin's own apps count: ten thousand to a page, or ten million to a book of text.
    pub ticks: i64,
    /// From 0 to 1.
    pub share: f32,
}

pub(crate) struct Shelf {
    dir: PathBuf,
    server: String,
    hands: Semaphore,
}

impl Shelf {
    pub fn new(dir: PathBuf, server: String) -> Self {
        Self { dir, server, hands: Semaphore::new(AT_ONCE) }
    }

    fn file(&self, id: &str) -> PathBuf {
        let id: String = id.chars().filter(char::is_ascii_alphanumeric).take(64).collect();
        self.dir.join(format!("{}-{id}", self.server))
    }

    /// The copy on this computer if the server still has the same one, or can't be asked.
    pub async fn fetch(&self, client: &Client, id: &str, tell: impl Fn(f32)) -> Result<Arc<Book>, BookError> {
        let file = self.file(id);
        let mut answer = match client.download(id).await {
            Ok(answer) => answer,
            Err(ApiError::Status(403)) => return Err(BookError::NotAllowed),
            Err(e) if e.is_transient() => {
                return match blocking(move || std::fs::read(file)).await {
                    Ok(data) => open(data).await,
                    Err(_) => Err(BookError::Offline),
                };
            }
            Err(e) => return Err(BookError::Api(e)),
        };
        let size = answer.size();
        if size.is_some_and(|s| s > LARGEST) {
            return Err(BookError::TooLarge);
        }
        let known = file.clone();
        let stored = blocking(move || {
            let same = size.is_some_and(|s| std::fs::metadata(&known).is_ok_and(|m| m.len() == s));
            let data = same.then(|| std::fs::read(&known).ok()).flatten()?;
            // The one read last is the last to go.
            let _ = std::fs::File::options().write(true).open(&known).and_then(|f| f.set_modified(SystemTime::now()));
            Some(data)
        });
        if let Some(data) = stored.await {
            return open(data).await;
        }
        let mut data = Vec::with_capacity(size.unwrap_or(0) as usize);
        let mut told = 0.0;
        while let Some(piece) = answer.chunk().await.map_err(|_| BookError::Offline)? {
            let piece: Bytes = piece;
            data.extend_from_slice(&piece);
            if data.len() as u64 > LARGEST {
                return Err(BookError::TooLarge);
            }
            let part = size.map_or(0.0, |s| data.len() as f32 / s.max(1) as f32);
            if part >= told + 0.02 {
                told = part;
                tell(part);
            }
        }
        if size.is_some_and(|s| s != data.len() as u64) {
            return Err(BookError::Offline);
        }
        let dir = self.dir.clone();
        let data = blocking(move || {
            // Without room for it on the disk it can still be read.
            if let Err(e) = keep(&dir, &file, &data) {
                let _ = std::fs::remove_file(file.with_extension("part"));
                eprintln!("The book couldn't be kept: {e}");
            }
            data
        });
        open(data.await).await
    }

    pub async fn leaf(&self, book: Arc<Book>, leaf: Leaf) -> Option<Arc<Sheet>> {
        let _hand = self.hands.acquire().await.ok()?;
        let sheet = blocking(move || match (&*book, leaf) {
            (Book::Pages(pages), Leaf::Page(n, width)) => pages.page(n, width).map(|p| match p {
                Page::Picture(data) => Sheet::Picture(data),
                Page::Drawn(w, h, data) => Sheet::Pixels(w, h, data),
            }),
            (Book::Text(text), Leaf::Chapter(n)) => text.chapter(n).map(Sheet::Chapter),
            (Book::Text(text), Leaf::Picture(name)) => text.picture(&name).map(Sheet::Picture),
            _ => Err(jellyvision_books::Error::Broken("no such part".into())),
        });
        sheet.await.ok().map(Arc::new)
    }
}

async fn open(data: Vec<u8>) -> Result<Arc<Book>, BookError> {
    // Files from anywhere are read here, and a reader that gives up on one shouldn't end the app.
    let opened = tokio::task::spawn_blocking(move || jellyvision_books::open(data)).await;
    let opened = opened.unwrap_or_else(|_| Err(jellyvision_books::Error::Broken("it can't be made out".into())));
    opened.map(Arc::new).map_err(BookError::Book)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(f).await {
        Ok(done) => done,
        // It panicked, or the program is closing.
        Err(_) => std::future::pending().await,
    }
}

fn keep(dir: &Path, file: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let part = file.with_extension("part");
    std::fs::write(&part, data)?;
    std::fs::rename(&part, file)?;
    let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?, e.path())))
        .filter(|(m, path)| m.is_file() && path != file)
        .map(|(m, path)| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), path))
        .collect();
    all.sort();
    let mut total = data.len() as u64 + all.iter().map(|(_, size, _)| size).sum::<u64>();
    for (_, size, path) in all {
        if total <= KEPT {
            break;
        }
        std::fs::remove_file(path)?;
        total -= size;
    }
    Ok(())
}
