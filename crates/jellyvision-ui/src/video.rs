//! The player and the surface its pictures land on.

use jellyvision_player::{
    FrameSink, Media, MemoryFrame, MpvPlayer, Options, Player, Preferences, Screen, Status, SystemScreen,
};
use rune::Waker;
use rune::native_surface::{ByteFrame, ColorInfo, Format, NativeSurface, PlaneRecycler};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Starts the player the first time something plays, away from the UI thread.
pub struct Video {
    pub surface: Arc<NativeSurface>,
    slot: Arc<Mutex<Slot>>,
    waker: Waker,
    options: Options,
    screen: Mutex<Box<dyn Screen>>,
}

#[derive(Default)]
struct Slot {
    player: Option<Box<dyn Player>>,
    starting: bool,
    error: Option<String>,
    /// Asked for while the player was still starting.
    waiting: Option<Media>,
    volume: f64,
    preferences: Preferences,
    size: (u32, u32),
}

impl Video {
    pub fn new(waker: Waker, volume: f64, options: Options) -> Self {
        let surface = Arc::new(NativeSurface::new());
        surface.set_waker(waker.clone());
        let slot = Slot { volume, ..Slot::default() };
        let wake = waker.clone();
        let screen = Mutex::new(Box::new(SystemScreen::new(Arc::new(move || wake()))) as Box<dyn Screen>);
        Self { surface, slot: Arc::new(Mutex::new(slot)), waker, options, screen }
    }

    /// With a player and a screen of the caller's making, for tests.
    pub fn with_player(waker: Waker, player: Box<dyn Player>, screen: Box<dyn Screen>) -> Self {
        let video = Self { screen: Mutex::new(screen), ..Self::new(waker, 100.0, Options::default()) };
        video.slot().player = Some(player);
        video
    }

    /// Fits the screen to the video, see [`Screen`]. Returns whether it is dark just now.
    pub fn fit_screen(&self, fps: Option<f64>) -> bool {
        let mut screen = self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        screen.fit(fps);
        screen.is_switching()
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn load(&self, media: Media) {
        let mut slot = self.slot();
        if let Some(player) = &mut slot.player {
            return player.load(&media);
        }
        slot.waiting = Some(media);
        drop(slot);
        self.start();
    }

    /// Has the player ready, or about to be. What sound can come out of only it knows.
    pub fn start(&self) {
        let mut slot = self.slot();
        if slot.player.is_some() || std::mem::replace(&mut slot.starting, true) {
            return;
        }
        slot.error = None;
        drop(slot);
        let (shared, options) = (self.slot.clone(), self.options.clone());
        let sink = Arc::new(Sink { surface: self.surface.clone(), pool: Arc::default(), next: AtomicU64::new(1) });
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let notify = waker.clone();
            let player = MpvPlayer::new(sink, Arc::new(move || notify()), &options);
            let mut slot = shared.lock().unwrap_or_else(PoisonError::into_inner);
            slot.starting = false;
            match player {
                Ok(mut player) => {
                    player.set_volume(slot.volume);
                    player.prefer(&slot.preferences);
                    player.set_output_size(slot.size.0, slot.size.1);
                    if let Some(media) = slot.waiting.take() {
                        player.load(&media);
                    }
                    slot.player = Some(Box::new(player));
                }
                Err(e) => slot.error = Some(e.to_string()),
            }
            drop(slot);
            waker();
        });
    }

    pub fn stop(&self) {
        let mut slot = self.slot();
        slot.waiting = None;
        slot.error = None;
        if let Some(player) = &mut slot.player {
            player.stop();
        }
    }

    pub fn with(&self, f: impl FnOnce(&mut dyn Player)) {
        if let Some(player) = &mut self.slot().player {
            f(&mut **player);
        }
    }

    pub fn prefer(&self, preferences: Preferences) {
        let mut slot = self.slot();
        if slot.preferences != preferences {
            if let Some(player) = &mut slot.player {
                player.prefer(&preferences);
            }
            slot.preferences = preferences;
        }
    }

    pub fn set_output_size(&self, width: u32, height: u32) {
        let mut slot = self.slot();
        if std::mem::replace(&mut slot.size, (width, height)) != (width, height)
            && let Some(player) = &mut slot.player
        {
            player.set_output_size(width, height);
        }
    }

    /// `Err` when the player itself couldn't start.
    pub fn status(&self) -> Result<Option<Status>, String> {
        let slot = self.slot();
        match &slot.error {
            Some(e) => Err(e.clone()),
            None => Ok(slot.player.as_ref().map(|p| p.status())),
        }
    }
}

struct Sink {
    surface: Arc<NativeSurface>,
    pool: Arc<Pool>,
    next: AtomicU64,
}

/// Buffers Rune has finished uploading, for the player to draw into again.
#[derive(Default)]
struct Pool(Mutex<Vec<Vec<u8>>>);

impl PlaneRecycler for Pool {
    fn recycle(&self, [pixels, _]: [Vec<u8>; 2]) {
        let mut pool = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if pool.len() < 4 {
            pool.push(pixels);
        }
    }
}

impl FrameSink for Sink {
    fn memory(&self, f: MemoryFrame) {
        let frame = ByteFrame::new(f.width, f.height, Format::Bgrx, ColorInfo::default(), [f.pixels, Vec::new()]);
        // Refused only for impossible sizes, and then the next frame is no better.
        let _ =
            self.surface.push_bytes_with_recycler(frame, self.next.fetch_add(1, Ordering::Relaxed), self.pool.clone());
    }

    fn recycled(&self) -> Option<Vec<u8>> {
        self.pool.0.lock().unwrap_or_else(PoisonError::into_inner).pop()
    }

    #[cfg(windows)]
    fn adapter(&self) -> Option<(i32, u32)> {
        rune::native_surface::windows::adapter_luid()
    }

    #[cfg(windows)]
    fn shared(&self, f: jellyvision_player::SharedFrame) {
        use rune::native_surface::windows::SharedTexture;
        if let Ok(texture) = SharedTexture::from_nt_handle(f.handle, f.width, f.height, Format::Bgra) {
            let texture = texture.on_release(f.release);
            let _ = self.surface.push_shared(texture, self.next.fetch_add(1, Ordering::Relaxed));
        }
    }

    fn clear(&self) {
        self.surface.clear();
    }
}
