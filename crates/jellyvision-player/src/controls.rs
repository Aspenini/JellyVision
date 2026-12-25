//! The system's own media controls: the overlay that comes up with the volume, the lock screen,
//! and the media keys while another program is in front.

use crate::Notify;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What is playing, as others see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub title: String,
    /// The series, or who plays the music.
    pub subtitle: String,
    pub album: String,
    pub music: bool,
    /// A picture file as it came from the server.
    pub picture: Option<Arc<[u8]>>,
    pub paused: bool,
    pub time: f64,
    pub duration: f64,
    pub has_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    Forward,
    Back,
    Seek(f64),
}

pub trait Controls: Send {
    /// Cheap to call as often as one likes. `None` takes them away.
    fn show(&mut self, now: Option<Now>);
    /// The next button somebody pressed there.
    fn pressed(&mut self) -> Option<Press>;
}

/// For systems without them, and where nothing may show outside the program.
pub struct NoControls;

impl Controls for NoControls {
    fn show(&mut self, _: Option<Now>) {}
    fn pressed(&mut self) -> Option<Press> {
        None
    }
}

/// The controls of the system this runs on.
pub fn system_controls(notify: Notify) -> Box<dyn Controls> {
    #[cfg(windows)]
    return Box::new(overlay::Overlay::new(notify));
    #[cfg(not(windows))]
    {
        drop(notify);
        Box::new(NoControls)
    }
}

/// Tells news from what the system works out by itself.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Told {
    now: Option<Now>,
    at: Option<Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Told {
    /// Whether `now` has to be passed on. The time only has to when it isn't where it would be by
    /// itself, and now and then to keep the two together.
    fn is_news(&mut self, now: &Option<Now>, at: Instant) -> bool {
        let same = match (&self.now, now) {
            (None, None) => true,
            (Some(old), Some(new)) => {
                let passed = self.at.map_or(Duration::ZERO, |then| at.saturating_duration_since(then));
                let expected = old.time + if old.paused { 0.0 } else { passed.as_secs_f64() };
                let settled = Now { time: old.time, ..new.clone() } == *old;
                settled && (new.time - expected).abs() < 1.5 && (old.paused || passed < Duration::from_secs(5))
            }
            _ => false,
        };
        if !same {
            (self.now, self.at) = (now.clone(), Some(at));
        }
        !same
    }
}

#[cfg(windows)]
mod overlay {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Mutex, PoisonError};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs as Moved,
        SystemMediaTransportControls as Smtc, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed, SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::{HSTRING, Result};

    type Presses = Arc<Mutex<VecDeque<Press>>>;

    /// Works on a thread of its own: every call goes to another process.
    pub struct Overlay {
        news: Option<Sender<Option<Now>>>,
        told: Told,
        presses: Presses,
        notify: Notify,
    }

    impl Overlay {
        pub fn new(notify: Notify) -> Self {
            Self { news: None, told: Told::default(), presses: Arc::default(), notify }
        }
    }

    impl Controls for Overlay {
        fn show(&mut self, now: Option<Now>) {
            if !self.told.is_news(&now, Instant::now()) {
                return;
            }
            let (presses, notify) = (&self.presses, &self.notify);
            let news = self.news.get_or_insert_with(|| {
                let (send, receive) = channel();
                let (presses, notify) = (presses.clone(), notify.clone());
                std::thread::spawn(move || {
                    // Safety: undone below, on this same thread, once everything made in between is gone.
                    let ready = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
                    // Without them the program is only a little less handy.
                    let _ = run(&receive, &presses, &notify);
                    if ready {
                        // Safety: see above.
                        unsafe { RoUninitialize() };
                    }
                });
                send
            });
            let _ = news.send(now);
        }

        fn pressed(&mut self) -> Option<Press> {
            self.presses.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
        }
    }

    fn run(news: &Receiver<Option<Now>>, presses: &Presses, notify: &Notify) -> Result<()> {
        // Never plays anything. It is the way to these controls that needs no window.
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let controls = player.SystemMediaTransportControls()?;
        let press = {
            let (presses, notify) = (presses.clone(), notify.clone());
            move |press| {
                presses.lock().unwrap_or_else(PoisonError::into_inner).push_back(press);
                notify();
            }
        };
        let moved = press.clone();
        controls.ButtonPressed(&TypedEventHandler::<Smtc, Pressed>::new(move |_, event| {
            press(match event.ok()?.Button()? {
                Button::Play => Press::Play,
                Button::Pause => Press::Pause,
                Button::Next => Press::Next,
                Button::Previous => Press::Previous,
                Button::Stop => Press::Stop,
                Button::FastForward => Press::Forward,
                Button::Rewind => Press::Back,
                _ => return Ok(()),
            });
            Ok(())
        }))?;
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::<Smtc, Moved>::new(move |_, event| {
            moved(Press::Seek(event.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 1e7));
            Ok(())
        }))?;
        let mut shown = None;
        while let Ok(mut now) = news.recv() {
            // Only the latest matters.
            while let Ok(newer) = news.try_recv() {
                now = newer;
            }
            controls.SetIsEnabled(now.is_some())?;
            show(&controls, &now, &shown)?;
            shown = now;
        }
        controls.SetIsEnabled(false)?;
        show(&controls, &None, &shown)
    }

    fn show(controls: &Smtc, now: &Option<Now>, shown: &Option<Now>) -> Result<()> {
        let display = controls.DisplayUpdater()?;
        let Some(now) = now else {
            controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
            display.ClearAll()?;
            return display.Update();
        };
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsFastForwardEnabled(!now.music)?;
        controls.SetIsRewindEnabled(!now.music)?;
        controls.SetIsPreviousEnabled(true)?;
        controls.SetIsNextEnabled(now.has_next)?;
        controls.SetPlaybackStatus(if now.paused {
            MediaPlaybackStatus::Paused
        } else {
            MediaPlaybackStatus::Playing
        })?;

        let labels = |n: &Now| (n.title.clone(), n.subtitle.clone(), n.album.clone(), n.music, n.picture.clone());
        if shown.as_ref().map(labels) != Some(labels(now)) {
            display.ClearAll()?;
            if now.music {
                display.SetType(MediaPlaybackType::Music)?;
                let music = display.MusicProperties()?;
                music.SetTitle(&HSTRING::from(&now.title))?;
                music.SetArtist(&HSTRING::from(&now.subtitle))?;
                music.SetAlbumTitle(&HSTRING::from(&now.album))?;
            } else {
                display.SetType(MediaPlaybackType::Video)?;
                let video = display.VideoProperties()?;
                video.SetTitle(&HSTRING::from(&now.title))?;
                video.SetSubtitle(&HSTRING::from(&now.subtitle))?;
            }
            // Fine without: a picture it can't read is no reason to have no buttons.
            if let Some(picture) = now.picture.as_deref().and_then(|p| reference(p).ok()) {
                display.SetThumbnail(&picture)?;
            }
            display.Update()?;
        }

        let span = |seconds: f64| TimeSpan { Duration: (seconds.max(0.0) * 1e7) as i64 };
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetStartTime(span(0.0))?;
        line.SetMinSeekTime(span(0.0))?;
        line.SetPosition(span(now.time.min(now.duration)))?;
        line.SetMaxSeekTime(span(now.duration))?;
        line.SetEndTime(span(now.duration))?;
        controls.UpdateTimelineProperties(&line)
    }

    fn reference(picture: &[u8]) -> Result<RandomAccessStreamReference> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(picture)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        RandomAccessStreamReference::CreateFromStream(&stream)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Stays switched off throughout, so that nothing of it shows on the computer it runs on.
        #[test]
        fn windows_has_the_controls_and_takes_a_picture() {
            // Safety: this thread belongs to the test and ends with it.
            let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let player = MediaPlayer::new().unwrap();
            player.CommandManager().unwrap().SetIsEnabled(false).unwrap();
            let controls = player.SystemMediaTransportControls().unwrap();
            controls.SetIsEnabled(false).unwrap();
            reference(&[1, 2, 3]).unwrap();
            let film = Now {
                title: "Film".into(),
                has_next: true,
                time: 5.0,
                duration: 60.0,
                picture: Some(Arc::new([1, 2, 3])),
                ..Now::default()
            };
            let song = Now { music: true, paused: true, subtitle: "Somebody".into(), ..film.clone() };
            show(&controls, &Some(film.clone()), &None).unwrap();
            assert!(controls.IsNextEnabled().unwrap());
            assert_eq!(controls.PlaybackStatus().unwrap(), MediaPlaybackStatus::Playing);
            let display = controls.DisplayUpdater().unwrap();
            assert_eq!(display.VideoProperties().unwrap().Title().unwrap(), "Film");
            show(&controls, &Some(song.clone()), &Some(film)).unwrap();
            assert_eq!(display.MusicProperties().unwrap().Artist().unwrap(), "Somebody");
            show(&controls, &None, &Some(song)).unwrap();
            assert!(!controls.IsEnabled().unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_news_is_passed_on() {
        let mut told = Told::default();
        let start = Instant::now();
        let after = |s: f64| start + Duration::from_secs_f64(s);
        let now = |time, paused| Some(Now { title: "Film".into(), time, paused, duration: 100.0, ..Now::default() });
        assert!(!told.is_news(&None, after(0.0)));
        assert!(told.is_news(&now(10.0, false), after(0.0)));
        assert!(!told.is_news(&now(12.0, false), after(2.0)), "it went on by itself");
        assert!(told.is_news(&now(40.0, false), after(3.0)), "somebody skipped");
        assert!(told.is_news(&now(41.0, true), after(4.0)));
        assert!(!told.is_news(&now(41.0, true), after(400.0)));
        assert!(told.is_news(&now(41.0, false), after(401.0)));
        assert!(told.is_news(&now(47.0, false), after(407.0)), "now and then all the same");
        assert!(told.is_news(&None, after(408.0)));
    }
}
