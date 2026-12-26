//! Artwork on its way from the engine to the screen, with a bound on what stays in memory.

use bytes::Bytes;
use jellyvision_core::api::Trickplay;
use jellyvision_core::{Command, Engine, ImageKind, ImageRef, Item, ItemKind};
use rune::{Image, ImageCache, Waker};
use std::cell::RefCell;
use std::collections::HashMap;

/// Decoded pixels kept for pages that may be shown again.
const LIMIT: u64 = 256 << 20;

/// Sizes to ask for. A few fixed steps, so a resized window mostly finds what it already has.
const WIDTHS: [u32; 8] = [120, 240, 360, 480, 720, 1280, 1920, 3840];

pub struct Art {
    cache: ImageCache,
    images: RefCell<HashMap<ImageRef, Entry>>,
}

struct Entry {
    state: State,
    /// The view that last used it.
    used: u64,
}

enum State {
    Asked,
    Decoding(Image),
    Ready(Image, u64),
    /// Not there, or not reachable: don't ask again until something changes.
    Missing,
}

impl Art {
    pub fn new(waker: Waker) -> Self {
        Self { cache: ImageCache::new(waker), images: RefCell::default() }
    }

    /// The picture if it is ready to draw. Otherwise it gets fetched, and the view runs again.
    pub fn get(&self, engine: &Engine, image: &ImageRef, frame: u64) -> Option<Image> {
        let mut images = self.images.borrow_mut();
        if let Some(entry) = images.get_mut(image) {
            entry.used = frame;
            return if let State::Ready(image, _) = &entry.state { Some(image.clone()) } else { None };
        }
        images.insert(image.clone(), Entry { state: State::Asked, used: frame });
        engine.send(Command::Art { image: image.clone(), ahead: false });
        None
    }

    /// The same, or while it isn't there yet, another size of it.
    pub fn best(&self, engine: &Engine, image: &ImageRef, frame: u64) -> Option<Image> {
        if let Some(ready) = self.get(engine, image, frame) {
            return Some(ready);
        }
        let mut images = self.images.borrow_mut();
        let same = |i: &ImageRef| (&i.item, &i.kind, &i.tag) == (&image.item, &image.kind, &image.tag);
        let ready = images.iter_mut().filter(|(i, e)| same(i) && matches!(e.state, State::Ready(..)));
        let (_, entry) = ready.max_by_key(|(i, _)| i.width)?;
        entry.used = frame;
        if let State::Ready(image, _) = &entry.state { Some(image.clone()) } else { None }
    }

    /// A picture from elsewhere, that nobody here keeps.
    pub fn decode(&self, data: &[u8]) -> Image {
        self.cache.load(data)
    }

    pub fn pixels(&self, w: u32, h: u32, data: &[u8]) -> Image {
        self.cache.rgba(w, h, data)
    }

    pub fn is_settled(&self, image: &ImageRef) -> bool {
        matches!(self.images.borrow().get(image), Some(Entry { state: State::Ready(..) | State::Missing, .. }))
    }

    pub fn arrived(&self, image: &ImageRef, bytes: Option<Bytes>) {
        if let Some(entry) = self.images.borrow_mut().get_mut(image) {
            entry.state = match bytes {
                Some(bytes) => State::Decoding(self.cache.load(&*bytes)),
                None => State::Missing,
            };
        }
    }

    /// Never fetched: the next view that shows it asks again.
    pub fn dropped(&self, image: &ImageRef) {
        self.images.borrow_mut().remove(image);
    }

    pub fn retry_missing(&self) {
        self.images.borrow_mut().retain(|_, e| !matches!(e.state, State::Missing));
    }

    /// Whether a picture became ready since the last call.
    pub fn poll(&self, frame: u64) -> bool {
        let mut images = self.images.borrow_mut();
        let (mut changed, mut total) = (false, 0);
        for entry in images.values_mut() {
            if let State::Decoding(image) = &entry.state {
                if image.error().is_some() {
                    entry.state = State::Missing;
                } else if is_ready(image) {
                    let bytes = image.size().map_or(0, |[w, h]| u64::from(w) * u64::from(h) * 4);
                    entry.state = State::Ready(image.clone(), bytes);
                    changed = true;
                }
            }
            if let State::Ready(_, bytes) = entry.state {
                total += bytes;
            }
        }
        if total > LIMIT {
            let mut old: Vec<_> = images
                .iter()
                .filter_map(|(k, e)| match e.state {
                    State::Ready(_, bytes) if e.used + 1 < frame => Some((e.used, bytes, k.clone())),
                    _ => None,
                })
                .collect();
            old.sort_unstable_by_key(|(used, ..)| *used);
            for (_, bytes, key) in old {
                if total <= LIMIT * 3 / 4 {
                    break;
                }
                images.remove(&key);
                total -= bytes;
            }
        }
        changed
    }
}

/// Tests have no graphics card for the pictures to be on, so there decoded is ready.
pub fn is_ready(image: &Image) -> bool {
    if cfg!(test) { image.size().is_some() } else { image.is_ready() }
}

fn image(item: &str, kind: ImageKind, tag: &str, width: f32) -> ImageRef {
    let width = WIDTHS.into_iter().find(|w| *w as f32 >= width * 0.9).unwrap_or(3840);
    ImageRef { item: item.into(), kind, tag: tag.into(), width }
}

/// Of a person with an account.
pub fn person(id: &str, tag: Option<&str>) -> Option<ImageRef> {
    tag.map(|tag| image(id, ImageKind::User, tag, 240.0))
}

/// The sheet with the small picture of a moment, and where in the sheet that is.
pub fn preview(item: &Item, source: &str, at: f64, width: f32) -> Option<(ImageRef, Trickplay, u32, u32)> {
    let sizes = item.trickplay.get(source)?;
    let fits = sizes.values().filter(|t| t.width as f32 >= width * 0.9).min_by_key(|t| t.width);
    let one = fits.or_else(|| sizes.values().max_by_key(|t| t.width))?;
    let (sheet, column, row) = one.at(at)?;
    let kind = ImageKind::Trickplay { sheet, interval: one.interval };
    Some((ImageRef { item: item.id.clone(), kind, tag: source.into(), width: one.width }, one.clone(), column, row))
}

/// `width` is in real pixels, as in all of these.
pub fn poster(id: &str, tag: Option<&str>, width: f32) -> Option<ImageRef> {
    Some(image(id, ImageKind::Primary, tag?, width))
}

/// The upright picture for an item; an episode borrows its series'.
pub fn poster_of(item: &Item, width: f32) -> Option<ImageRef> {
    match (item.kind, &item.series_id, &item.series_primary_image_tag) {
        (ItemKind::Episode, Some(series), Some(tag)) => Some(image(series, ImageKind::Primary, tag, width)),
        // Songs rarely have a picture of their own.
        (ItemKind::Audio, ..) if !item.image_tags.contains_key("Primary") => {
            poster(item.album_id.as_deref()?, item.album_primary_image_tag.as_deref(), width)
        }
        _ => poster(&item.id, item.image_tags.get("Primary").map(String::as_str), width),
    }
}

/// The wide picture for an item: a still for episodes, scenery for everything else.
pub fn wide_of(item: &Item, width: f32) -> Option<ImageRef> {
    if item.kind == ItemKind::Episode
        && let Some(tag) = item.image_tags.get("Primary")
    {
        return Some(image(&item.id, ImageKind::Primary, tag, width));
    }
    backdrop_of(item, width)
        .or_else(|| Some(image(&item.id, ImageKind::Thumb, item.image_tags.get("Thumb")?, width)))
        .or_else(|| poster_of(item, width))
}

pub fn backdrop_of(item: &Item, width: f32) -> Option<ImageRef> {
    if let Some(tag) = item.backdrop_image_tags.first() {
        return Some(image(&item.id, ImageKind::Backdrop, tag, width));
    }
    let parent = item.parent_backdrop_item_id.as_ref()?;
    Some(image(parent, ImageKind::Backdrop, item.parent_backdrop_image_tags.first()?, width))
}
