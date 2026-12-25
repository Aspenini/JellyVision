use crate::CacheError;
use bytes::Bytes;
use jellyvision_api::{Client, ImageRef};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// Pictures on disk, oldest-used thrown out first once they outgrow `limit` bytes.
///
/// Files are named by picture, width and tag, and a picture that changes gets a new tag, so
/// nothing here ever goes stale; it is only ever unused.
pub struct Artwork {
    dir: PathBuf,
    limit: u64,
    files: Mutex<Files>,
}

#[derive(Default)]
struct Files {
    known: HashMap<u64, Entry>,
    bytes: u64,
}

struct Entry {
    size: u64,
    used: SystemTime,
}

/// Rewriting a file's time on every look would turn scrolling into disk writes.
const TOUCH_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

fn key(image: &ImageRef) -> u64 {
    // `DefaultHasher::new()` is keyed with zeros, so names are the same on every run.
    let mut h = DefaultHasher::new();
    image.hash(&mut h);
    h.finish()
}

impl Artwork {
    /// Reads the folder's listing, so call it off the UI thread.
    pub fn open(dir: impl Into<PathBuf>, limit: u64) -> Result<Self, CacheError> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let mut files = Files::default();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(key) = name.to_str().and_then(|n| u64::from_str_radix(n, 16).ok()) else {
                // A download that a crash cut short.
                if Path::new(&name).extension().is_some_and(|e| e == "part") {
                    let _ = std::fs::remove_file(entry.path());
                }
                continue;
            };
            let meta = entry.metadata()?;
            files.bytes += meta.len();
            let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.known.insert(key, Entry { size: meta.len(), used });
        }
        let art = Self { dir, limit, files: Mutex::new(files) };
        art.trim();
        Ok(art)
    }

    fn files(&self) -> MutexGuard<'_, Files> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn path(&self, key: u64) -> PathBuf {
        self.dir.join(format!("{key:016x}"))
    }

    pub fn bytes_on_disk(&self) -> u64 {
        self.files().bytes
    }

    /// The picture from disk, or `None` if it was never downloaded or has been thrown out.
    pub async fn cached(&self, image: &ImageRef) -> Option<Bytes> {
        let key = key(image);
        let touch = {
            let mut files = self.files();
            let entry = files.known.get_mut(&key)?;
            let now = SystemTime::now();
            let old = now.duration_since(entry.used).unwrap_or_default() > TOUCH_AFTER;
            entry.used = now;
            old
        };
        let path = self.path(key);
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) if !bytes.is_empty() => bytes,
            // Deleted behind our back: forget it, so it is fetched again.
            _ => {
                self.forget(key);
                return None;
            }
        };
        if touch {
            let _ = tokio::task::spawn_blocking(move || {
                std::fs::File::options().write(true).open(path)?.set_modified(SystemTime::now())
            })
            .await;
        }
        Some(bytes.into())
    }

    /// The picture from disk or, failing that, the server. Dropping the future cancels the
    /// download and leaves nothing half-written under the picture's name.
    pub async fn fetch(&self, client: &Client, image: &ImageRef) -> Result<Bytes, CacheError> {
        if let Some(bytes) = self.cached(image).await {
            return Ok(bytes);
        }
        let bytes = client.image(image).await?;
        self.store(image, &bytes).await?;
        Ok(bytes)
    }

    async fn store(&self, image: &ImageRef, bytes: &Bytes) -> Result<(), CacheError> {
        let key = key(image);
        let part = self.dir.join(format!("{key:016x}.part"));
        tokio::fs::write(&part, bytes).await?;
        tokio::fs::rename(&part, self.path(key)).await?;
        let over = {
            let mut files = self.files();
            let size = bytes.len() as u64;
            let old = files.known.insert(key, Entry { size, used: SystemTime::now() });
            files.bytes = files.bytes + size - old.map_or(0, |e| e.size);
            files.bytes > self.limit
        };
        if over {
            self.trim();
        }
        Ok(())
    }

    fn forget(&self, key: u64) {
        let mut files = self.files();
        if let Some(entry) = files.known.remove(&key) {
            files.bytes -= entry.size;
        }
    }

    /// Goes down to nine tenths of the limit, so a full cache doesn't trim on every download.
    fn trim(&self) {
        let doomed: Vec<u64> = {
            let mut files = self.files();
            if files.bytes <= self.limit {
                return;
            }
            let mut by_age: Vec<(SystemTime, u64, u64)> =
                files.known.iter().map(|(k, e)| (e.used, *k, e.size)).collect();
            by_age.sort_unstable();
            let target = self.limit / 10 * 9;
            let mut doomed = Vec::new();
            for (_, key, size) in by_age {
                if files.bytes <= target {
                    break;
                }
                files.known.remove(&key);
                files.bytes -= size;
                doomed.push(key);
            }
            doomed
        };
        for key in doomed {
            let _ = std::fs::remove_file(self.path(key));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyvision_api::ImageKind;

    fn image(n: u32) -> ImageRef {
        ImageRef { item: n.to_string(), kind: ImageKind::Primary, tag: "t".into(), width: 300 }
    }

    #[tokio::test]
    async fn the_least_recently_used_pictures_go_first() {
        let dir = tempfile::tempdir().unwrap();
        let art = Artwork::open(dir.path(), 1000).unwrap();
        let picture = Bytes::from(vec![7u8; 300]);
        for n in 0..3 {
            art.store(&image(n), &picture).await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(art.cached(&image(0)).await.is_some());
        tokio::time::sleep(Duration::from_millis(5)).await;
        art.store(&image(3), &picture).await.unwrap();
        assert!(art.bytes_on_disk() <= 1000);
        assert!(art.cached(&image(1)).await.is_none(), "the oldest went");
        assert!(art.cached(&image(0)).await.is_some(), "the one just used stayed");
    }

    #[tokio::test]
    async fn pictures_survive_a_restart_and_half_downloads_do_not() {
        let dir = tempfile::tempdir().unwrap();
        Artwork::open(dir.path(), 1000).unwrap().store(&image(1), &Bytes::from_static(b"abc")).await.unwrap();
        std::fs::write(dir.path().join("00000000000000aa.part"), b"half").unwrap();
        let art = Artwork::open(dir.path(), 1000).unwrap();
        assert_eq!(art.cached(&image(1)).await.unwrap(), "abc");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
