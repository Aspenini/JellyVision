//! What the system's media controls show, and what pressing them does.

use crate::state::Ui;
use crate::{art, format};
use jellyvision_core::{Command, ImageRef, Item, ItemKind};
use jellyvision_player::{Now, Phase, Press};
use rune::Tx;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) struct Cover {
    pub image: ImageRef,
    pub file: Option<Arc<[u8]>>,
}

/// With the window in front, Windows sends a media key both to it and to the controls.
const TWICE: Duration = Duration::from_millis(400);

impl Ui {
    /// Whether a press counts, or is the other half of the one before.
    pub(crate) fn takes_media_key(&mut self) -> bool {
        let new = self.media_key.is_none_or(|at| at.elapsed() > TWICE);
        if new {
            self.media_key = Some(Instant::now());
        }
        new
    }

    pub(crate) fn follow_system_controls(&mut self, tx: &mut Tx) -> bool {
        // Between two videos the controls stay as they are, rather than going and coming back.
        if self.watching.as_ref().is_none_or(|w| w.error.is_some() || w.playback.is_some()) {
            let now = self.now();
            self.video.show_outside(now);
        }
        let Some(press) = self.video.pressed_outside() else { return false };
        // Dragging the position sends many of these, and no key does.
        if let Press::Seek(to) = press {
            self.seek(to, true);
            return true;
        }
        if self.watching.is_none() || !self.takes_media_key() {
            return false;
        }
        match press {
            Press::Play => self.set_paused(false, tx),
            Press::Pause => self.set_paused(true, tx),
            Press::Next => self.play_next(tx),
            Press::Previous => self.play_previous(tx),
            Press::Stop => self.stop_watching(tx),
            Press::Forward => self.skip(30.0, tx),
            Press::Back => self.skip(-10.0, tx),
            Press::Seek(_) => {}
        }
        true
    }

    fn now(&mut self) -> Option<Now> {
        let w = self.watching.as_ref().filter(|w| w.error.is_none())?;
        let playback = w.playback.clone()?;
        let item = &playback.item;
        let picture = art::poster_of(item, 240.0);
        if self.cover.as_ref().map(|c| &c.image) != picture.as_ref() {
            self.cover = picture.map(|image| {
                self.engine.send(Command::Art { image: image.clone(), ahead: false });
                Cover { image, file: None }
            });
        }
        let music = item.kind.is_sound();
        let on = self.on_now(&item.id).filter(|_| w.live).map(|s| s.item.name.clone());
        Some(Now {
            title: item.name.clone(),
            music,
            album: item.album.clone().unwrap_or_default(),
            subtitle: on.unwrap_or_else(|| subtitle(item)),
            picture: self.cover.as_ref().and_then(|c| c.file.clone()),
            paused: w.status.paused || w.status.phase != Phase::Playing,
            time: w.status.time,
            duration: w.duration(),
            has_next: self.next_item().is_some(),
        })
    }
}

fn subtitle(item: &Item) -> String {
    match item.kind {
        ItemKind::Episode => {
            let parts = [item.series_name.clone(), format::episode_number(item)];
            parts.into_iter().flatten().collect::<Vec<_>>().join("  ")
        }
        ItemKind::Audio | ItemKind::AudioBook => format::artists(item),
        _ => item.production_year.map(|y| y.to_string()).unwrap_or_default(),
    }
}
