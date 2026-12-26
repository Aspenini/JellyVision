//! Everything JellyVision shows, drawn with Rune.
//!
//! [`Ui`] is the whole state. Its view functions only read it; everything slow happens in the
//! engine and the player, whose news [`Ui::poll`] picks up.

#![forbid(unsafe_code)]

mod acts;
mod art;
mod desk;
mod format;
mod help;
mod icons;
mod lang;
mod leaf;
mod manage;
mod pad;
mod pages;
mod parts;
mod queue;
mod read;
mod remote;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod together;
mod trouble;
mod typing;
mod video;
mod watch;
mod who;

pub use manage::Thing;
pub use pad::Pad;
pub use state::{Page, Ui};
pub use video::Video;

use rune::{App, AppHandle, AppSpec, Color, ColorScheme, GpuBudget, Waker};
use std::sync::Arc;
use std::time::Duration;

/// The application, ready to run. `start` builds the state once Rune can be woken up.
pub fn app(start: impl FnOnce(Waker) -> Ui + 'static) -> App<Ui> {
    let mut spec = AppSpec::without_init("JellyVision", (1360.0, 860.0), pages::view);
    spec.min_size = Some((380.0, 480.0));
    spec.poll = Some(Ui::poll);
    spec.on_key = Some(Ui::on_key);
    let app = App::new(spec);
    let handle: AppHandle<Ui> = app.handle();
    let waker: Waker = Arc::new(move || handle.wake());
    app.color_scheme(ColorScheme::Dark)
        .image_gpu_budget(Some(GpuBudget { resident: 192 << 20, volatile: 0 }))
        .media_keys()
        .on_quit_cleanup(Duration::from_secs(3), |ui, cleanup, _| {
            let left = ui.leave();
            std::thread::spawn(move || {
                // Ends with an error, which is how it says that it is done.
                let _ = left.recv();
                cleanup.finish();
            });
        })
        .init(move || start(waker))
}

/// What the window shows before its first frame.
pub fn background() -> Color {
    theme::theme(Default::default()).bg
}
