//! Switches the screen to a refresh rate the video fits, so that every frame stays up equally long.

use crate::Notify;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The screen this program fills.
pub trait Screen: Send {
    /// Fits the screen to a video of so many frames a second, or with `None` puts it back.
    /// Returns at once; asking for the same again does nothing.
    fn fit(&mut self, fps: Option<f64>);
    /// Whether the screen is dark because it is switching.
    fn is_switching(&self) -> bool;
}

/// For systems where this can't be done, and for tests.
pub struct FixedScreen;

impl Screen for FixedScreen {
    fn fit(&mut self, _: Option<f64>) {}
    fn is_switching(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct State {
    asked: Option<f64>,
    /// Requests the thread hasn't finished yet.
    open: usize,
    dark: bool,
}

/// Does its switching on a thread of its own: Windows takes seconds over it.
pub struct SystemScreen {
    state: Arc<Mutex<State>>,
    requests: Option<Sender<Option<f64>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    notify: Notify,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SystemScreen {
    pub fn new(notify: Notify) -> Self {
        Self { state: Arc::default(), requests: None, thread: None, notify }
    }
}

impl Screen for SystemScreen {
    fn fit(&mut self, fps: Option<f64>) {
        let mut state = lock(&self.state);
        if state.asked == fps {
            return;
        }
        let (all, notify) = (self.state.clone(), self.notify.clone());
        let (requests, thread) = (&mut self.requests, &mut self.thread);
        let requests = requests.get_or_insert_with(|| {
            let (send, receive) = channel::<Option<f64>>();
            *thread = Some(std::thread::spawn(move || {
                let mut changed = None;
                let dark = |dark| {
                    lock(&all).dark = dark;
                    notify();
                };
                for fps in receive {
                    // Another video follows, or the window was only left for a moment: go
                    // straight from rate to rate.
                    if lock(&all).open == 1 {
                        system::fit(&mut changed, fps, dark);
                    }
                    lock(&all).open -= 1;
                }
                system::fit(&mut changed, None, dark);
            }));
            send
        });
        state.asked = fps;
        if requests.send(fps).is_ok() {
            state.open += 1;
        }
    }

    fn is_switching(&self) -> bool {
        lock(&self.state).dark
    }
}

impl Drop for SystemScreen {
    fn drop(&mut self) {
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a rate that Windows gives as a whole number really is: 23 stands for 23.976, 59 for 59.94.
fn exact(hz: u32) -> f64 {
    let next = hz + 1;
    if next.is_multiple_of(24) || next.is_multiple_of(30) { f64::from(next) / 1.001 } else { f64::from(hz) }
}

/// The rate to switch to for a video, or `None` to leave the screen as it is.
fn choose(rates: &[u32], now: u32, fps: f64) -> Option<u32> {
    if !(10.0..=300.0).contains(&fps) {
        return None;
    }
    // How far the rate is from showing each frame the same number of times.
    let off = |hz: u32| {
        let times = exact(hz) / fps;
        if times < 0.99 { f64::MAX } else { (times / times.round() - 1.0).abs() }
    };
    // Perfect, or one frame repeated in about 40 seconds, as 23.976 has at 24. Beyond that a
    // switch gains nothing.
    let grade = |hz: u32| match off(hz) {
        x if x < 0.000_3 => 0,
        x if x < 0.001_5 => 1,
        _ => 2,
    };
    let far = |hz: u32| (exact(hz) / exact(now)).ln().abs();
    let better = rates.iter().copied().filter(|hz| grade(*hz) < grade(now));
    better.min_by(|a, b| grade(*a).cmp(&grade(*b)).then(far(*a).total_cmp(&far(*b))))
}

#[cfg(not(windows))]
mod system {
    pub type Changed = ();
    pub fn fit(_: &mut Option<Changed>, _: Option<f64>, _: impl Fn(bool)) {}
}

#[cfg(windows)]
mod system {
    use std::time::Duration;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{BOOL, PCWSTR};

    /// Screens stay dark a little longer than Windows takes.
    const SETTLE: Duration = Duration::from_millis(1500);

    /// The name Windows has for a screen.
    pub type Changed = [u16; 32];

    /// `dark` hears when the screen starts and stops switching.
    pub fn fit(changed: &mut Option<Changed>, fps: Option<f64>, dark: impl Fn(bool)) {
        let Some(fps) = fps else {
            if let Some(screen) = changed.take() {
                dark(true);
                // SAFETY: a name that ends in a zero; no mode means the one in the settings.
                unsafe { ChangeDisplaySettingsExW(PCWSTR(screen.as_ptr()), None, None, CDS_TYPE(0), None) };
                dark(false);
            }
            return;
        };
        // The window may still be on its way to filling the screen.
        let look = || {
            let mut looks = (0..10).map(|n| {
                std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 200 }));
                filled()
            });
            looks.find_map(|screen| screen)
        };
        let Some(screen) = changed.or_else(look) else { return };
        if let Some(mode) = mode_for(&screen, fps) {
            dark(true);
            // Temporary: Windows itself undoes it if this program ends without doing so.
            // SAFETY: a name that ends in a zero, and a mode Windows has just listed for it.
            let done =
                unsafe { ChangeDisplaySettingsExW(PCWSTR(screen.as_ptr()), Some(&mode), None, CDS_FULLSCREEN, None) };
            if done == DISP_CHANGE_SUCCESSFUL {
                *changed = Some(screen);
                std::thread::sleep(SETTLE);
            }
            dark(false);
        }
    }

    /// The best of the screen's modes that differ from the present one only in their rate.
    pub fn mode_for(screen: &Changed, fps: f64) -> Option<DEVMODEW> {
        let read = |which: ENUM_DISPLAY_SETTINGS_MODE| {
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            // SAFETY: a name that ends in a zero, and a structure that knows its size.
            let found = unsafe {
                EnumDisplaySettingsExW(PCWSTR(screen.as_ptr()), which, &mut mode, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            };
            found.as_bool().then_some(mode)
        };
        // SAFETY: for screens, this is the member Windows fills in.
        let flags = |m: &DEVMODEW| unsafe { m.Anonymous2.dmDisplayFlags };
        let now = read(ENUM_CURRENT_SETTINGS)?;
        let same = |m: &DEVMODEW| {
            (m.dmPelsWidth, m.dmPelsHeight, m.dmBitsPerPel) == (now.dmPelsWidth, now.dmPelsHeight, now.dmBitsPerPel)
                && flags(m) == flags(&now)
        };
        let modes = (0..).map_while(|n| read(ENUM_DISPLAY_SETTINGS_MODE(n))).filter(same);
        let modes: Vec<DEVMODEW> = modes.collect();
        let rates: Vec<u32> = modes.iter().map(|m| m.dmDisplayFrequency).collect();
        let best = super::choose(&rates, now.dmDisplayFrequency, fps)?;
        modes.into_iter().find(|m| m.dmDisplayFrequency == best)
    }

    /// The screen that a window of this program fills completely.
    fn filled() -> Option<Changed> {
        unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
            // SAFETY: `found` is the `Option` below, which outlives the enumeration; the other
            // calls only fill in what they are given.
            unsafe {
                let (mut owner, mut rect) = (0, RECT::default());
                GetWindowThreadProcessId(window, Some(&mut owner));
                if owner != GetCurrentProcessId()
                    || !IsWindowVisible(window).as_bool()
                    || GetWindowRect(window, &mut rect).is_err()
                {
                    return true.into();
                }
                let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
                let Some((name, area)) = describe(monitor) else { return true.into() };
                let fills = rect.left <= area.left
                    && rect.top <= area.top
                    && rect.right >= area.right
                    && rect.bottom >= area.bottom;
                if fills {
                    *(found.0 as *mut Option<Changed>) = Some(name);
                }
                (!fills).into()
            }
        }
        let mut found: Option<Changed> = None;
        // Stopping early counts as an error, and nothing else can go wrong.
        // SAFETY: `look` gets a pointer to `found`, and is done with it when this returns.
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
        found
    }

    fn describe(monitor: HMONITOR) -> Option<(Changed, RECT)> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the size says that it is the longer of the two structures.
        let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) };
        known.as_bool().then_some((info.szDevice, info.monitorInfo.rcMonitor))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::Foundation::POINT;

        /// Asks Windows whether it would, and never does it.
        #[test]
        fn windows_accepts_the_modes_chosen() {
            // SAFETY: takes a point and gives a handle.
            let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
            let Some((screen, _)) = describe(primary) else { return };
            for fps in [23.976, 24.0, 25.0, 29.97, 50.0, 59.94, 60.0] {
                let Some(mode) = mode_for(&screen, fps) else { continue };
                eprintln!("{fps}: {} Hz", mode.dmDisplayFrequency);
                // SAFETY: as in `fit`; the flag makes it a question.
                let answer =
                    unsafe { ChangeDisplaySettingsExW(PCWSTR(screen.as_ptr()), Some(&mode), None, CDS_TEST, None) };
                assert_eq!(answer, DISP_CHANGE_SUCCESSFUL, "{fps}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_fits_the_video() {
        let tv = [23, 24, 25, 29, 30, 50, 59, 60, 100, 119, 120];
        assert_eq!(choose(&tv, 60, 24000.0 / 1001.0), Some(119), "each frame five times, and nearest to 60");
        assert_eq!(choose(&tv, 60, 24.0), Some(120));
        assert_eq!(choose(&tv, 60, 25.0), Some(50));
        assert_eq!(choose(&tv, 60, 30000.0 / 1001.0), Some(59));
        assert_eq!(choose(&[23, 24, 60], 60, 24000.0 / 1001.0), Some(23));
        assert_eq!(choose(&[24, 60], 60, 24000.0 / 1001.0), Some(24), "close, and much better than uneven");
    }

    #[test]
    fn it_only_changes_for_something_better() {
        assert_eq!(choose(&[60, 120], 120, 24.0), None, "fits as it is");
        assert_eq!(choose(&[60, 120], 120, 60.0), None);
        assert_eq!(choose(&[59, 60], 60, 25.0), None, "nothing fits");
        assert_eq!(choose(&[24, 30], 60, 50.0), None, "too slow to show every frame");
        assert_eq!(choose(&[24, 60], 60, 0.0), None, "unknown");
    }
}
