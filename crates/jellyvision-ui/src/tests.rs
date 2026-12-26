//! The whole interface, driven like a user would, against the made-up server and a player that
//! only remembers what it was told.

use crate::manage::Thing;
use crate::pad::Pad;
use crate::state::{Page, Stage, Ui};
use crate::video::Video;
use jellyvision_core::{Account, Command, Config, Dirs, Engine, SecretStore};
use jellyvision_player::{
    Controls, Device, Media, Now, Phase, Player, Preferences, Press, Screen, Status, Track, TrackKind,
};
use jellyvision_testserver::{Server, TOKEN};
use rune::{Env, Key, KeyEvent, Mods, PointerButton, Runtime};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Known;

impl SecretStore for Known {
    fn read(&self, _: &str) -> Option<String> {
        Some(TOKEN.into())
    }
    fn write(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn delete(&self, _: &str) {}
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<(Vec<String>, Status)>>);

impl Fake {
    fn did(&self, what: String) {
        self.0.lock().unwrap().0.push(what);
    }
    fn set(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.0.lock().unwrap().1);
    }
    fn did_last(&self, n: usize) -> Vec<String> {
        self.0.lock().unwrap().0.iter().rev().take(n).cloned().collect()
    }
    fn last(&self) -> String {
        self.0.lock().unwrap().0.last().cloned().unwrap_or_default()
    }
}

impl Player for Fake {
    fn load(&mut self, media: &Media) {
        self.did(format!("load at {:.0}", media.start));
        let track = |id, kind, label: &str, selected| Track { id, kind, label: label.into(), selected, file: None };
        // The original brings its own tracks; a converted video has one sound and files beside it.
        let tracks = if media.subtitles.is_empty() {
            vec![
                track(1, TrackKind::Audio, "English", true),
                track(2, TrackKind::Audio, "German", false),
                track(1, TrackKind::Subtitle, "English", false),
            ]
        } else {
            let files = media.subtitles.iter().zip(1..);
            let files = files.map(|(s, id)| Track {
                file: Some(s.url.clone()),
                ..track(id, TrackKind::Subtitle, &s.title, s.selected)
            });
            std::iter::once(track(1, TrackKind::Audio, "AAC", true)).chain(files).collect()
        };
        self.set(|s| {
            *s = Status {
                phase: Phase::Playing,
                time: media.start,
                duration: 2700.0,
                speed: 1.0,
                tracks: tracks.into(),
                ..Status::default()
            }
        });
    }
    fn stop(&mut self) {
        self.did("stop".into());
        self.set(|s| *s = Status::default());
    }
    fn set_paused(&mut self, paused: bool) {
        self.did(format!("paused {paused}"));
        self.set(|s| s.paused = paused);
    }
    fn seek(&mut self, to: f64, exact: bool) {
        self.did(format!("seek {to:.0} {exact}"));
        self.set(|s| s.time = to);
    }
    fn set_volume(&mut self, percent: f64) {
        self.did(format!("volume {percent:.0}"));
    }
    fn set_muted(&mut self, muted: bool) {
        self.set(|s| s.muted = muted);
    }
    fn set_speed(&mut self, speed: f64) {
        self.did(format!("speed {speed}"));
    }
    fn select(&mut self, kind: TrackKind, track: Option<i64>) {
        self.did(format!("select {kind:?} {track:?}"));
        self.set(|s| {
            let mut tracks = s.tracks.to_vec();
            for t in tracks.iter_mut().filter(|t| t.kind == kind) {
                t.selected = Some(t.id) == track;
            }
            s.tracks = tracks.into();
        });
    }
    fn set_subtitle_delay(&mut self, seconds: f64) {
        self.did(format!("subtitles {seconds}"));
    }
    fn prefer(&mut self, p: &Preferences) {
        self.did(format!("prefer {p:?}"));
    }
    fn set_output_size(&mut self, _: u32, _: u32) {}
    fn status(&self) -> Status {
        self.0.lock().unwrap().1.clone()
    }
}

/// What was asked of it, and whether it is dark.
#[derive(Clone, Default)]
struct FakeScreen(Arc<Mutex<(Option<f64>, bool)>>);

impl Screen for FakeScreen {
    fn fit(&mut self, fps: Option<f64>) {
        self.0.lock().unwrap().0 = fps;
    }
    fn is_switching(&self) -> bool {
        self.0.lock().unwrap().1
    }
}

/// What it shows, and what is still to be pressed.
#[derive(Clone, Default)]
struct FakeControls(Arc<Mutex<(Option<Now>, Vec<Press>)>>);

impl FakeControls {
    fn press(&self, what: Press) {
        self.0.lock().unwrap().1.push(what);
    }
    fn shown(&self) -> Option<Now> {
        self.0.lock().unwrap().0.clone()
    }
}

impl Controls for FakeControls {
    fn show(&mut self, now: Option<Now>) {
        self.0.lock().unwrap().0 = now;
    }
    fn pressed(&mut self) -> Option<Press> {
        self.0.lock().unwrap().1.pop()
    }
}

struct Test {
    rt: Runtime<Ui>,
    player: Fake,
    controls: FakeControls,
    screen: FakeScreen,
    server: Server,
    _dir: tempfile::TempDir,
}

impl Test {
    fn start(signed_in: bool) -> Self {
        let server = Server::start(0, 300).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dirs = Dirs { config: dir.path().join("config"), cache: dir.path().join("cache") };
        let account = Account {
            server: server.address().into(),
            server_id: "testserver".into(),
            server_name: "Test".into(),
            user_id: "user1".into(),
            user_name: "demo".into(),
            picture: None,
        };
        let config = Config {
            account: signed_in.then_some(account),
            reduced_motion: true,
            language: "en".into(),
            ..Config::load(&dirs.config)
        };
        let player = Fake::default();
        let fake = Box::new(player.clone());
        let fake_screen = FakeScreen::default();
        let screen = Box::new(fake_screen.clone());
        let controls = FakeControls::default();
        let fake_controls = Box::new(controls.clone());
        let app = crate::app(move |waker| {
            let wake = waker.clone();
            let engine = Engine::start(config.clone(), dirs, Arc::new(Known), "Test".into(), move || wake()).unwrap();
            Ui::new(engine, config, Video::with_player(waker.clone(), fake, screen, fake_controls), waker)
        });
        let mut rt = app.headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
        // Controllers are only heard in front.
        rt.window_focus(true);
        Self { rt, player, controls, screen: fake_screen, server, _dir: dir }
    }

    /// Home, with everything on it.
    fn home() -> Self {
        let mut t = Self::start(true);
        t.until("home", |t| t.rt.state.home.as_ref().is_some_and(|h| h.len() >= 4) && t.has("play"));
        t
    }

    /// Draws until `done`, in step with the real clock the background works by.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        loop {
            self.rt.frame(1.0 / 60.0);
            if done(self) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// Lets `seconds` go by on the interface's clock.
    fn pass(&mut self, seconds: f64) {
        for _ in 0..(seconds * 60.0) as usize {
            self.rt.frame(1.0 / 60.0);
        }
    }

    fn rect(&self, key: &str) -> Option<[f32; 4]> {
        self.rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
    }

    fn has(&self, key: &str) -> bool {
        self.rect(key).is_some()
    }

    fn says(&self, what: &str) -> bool {
        self.rt.elements().iter().any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(what)))
    }

    fn click(&mut self, key: &str) {
        self.pass(0.1);
        let [x, y, w, h] = self.rect(key).unwrap_or_else(|| panic!("no {key} on screen"));
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        self.rt.pointer_move(x, y);
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.pass(0.1);
    }

    /// Scrolls the page until `key` is well on screen.
    fn show(&mut self, key: &str) {
        for _ in 0..40 {
            match self.rect(key) {
                Some([_, y, _, h]) if y < 80.0 => self.rt.wheel(640.0, 400.0, 200.0 + h),
                Some([_, y, _, h]) if y + h > 720.0 => self.rt.wheel(640.0, 400.0, -200.0),
                Some(_) => return,
                None => self.rt.wheel(640.0, 400.0, -200.0),
            }
            self.pass(0.4);
        }
        panic!("{key} can't be scrolled to");
    }

    fn press(&mut self, key: Key) {
        self.rt.key(KeyEvent { key, mods: Default::default() });
        self.pass(0.05);
    }

    fn pad(&mut self, pad: Pad) {
        self.rt.update(|ui, tx| ui.on_pad(pad, false, tx));
        self.pass(0.1);
    }

    /// Goes on with Tab until `key` has the focus, and presses it.
    fn tab_to(&mut self, key: &str) {
        for _ in 0..120 {
            if self.focus() == key {
                return self.press(Key::Enter);
            }
            self.press(Key::Tab);
        }
        panic!("Tab doesn't reach {key}; it is at {}", self.focus());
    }

    /// Moves about with a controller until `key` has the focus, and presses it.
    fn steer_to(&mut self, key: &str) {
        self.until(key, |t| t.has(key));
        for _ in 0..60 {
            let now = self.focus();
            if now == key {
                return self.pad(Pad::South);
            }
            let (Some(from), Some(to)) = (self.rect(&now), self.rect(key)) else {
                self.pad(Pad::Down);
                continue;
            };
            // Rows overlap when one stands beside the other.
            let below = to[1] >= from[1] + from[3] - 1.0;
            let above = to[1] + to[3] <= from[1] + 1.0;
            let right = to[0] + to[2] / 2.0 > from[0] + from[2] / 2.0;
            self.pad(match (below, above, right) {
                (true, ..) => Pad::Down,
                (_, true, _) => Pad::Up,
                (.., true) => Pad::Right,
                _ => Pad::Left,
            });
            self.pass(0.1);
        }
        panic!("a controller doesn't reach {key}; it is at {}", self.focus());
    }

    /// The dashboard, at one of its sections.
    fn office(section: &str) -> Self {
        let mut t = Self::home();
        t.until("the way there", |t| t.has("rail-page-office"));
        t.click("rail-page-office");
        t.until("the dashboard", |t| t.says("Jellyfin 10.11"));
        t.click(&format!("office-{section}"));
        t
    }

    /// Moves about on the keyboard on screen until `key` has the focus, and presses it.
    fn type_on_screen(&mut self, key: &str) {
        for _ in 0..30 {
            let now = self.focus();
            if now == key {
                return self.pad(Pad::South);
            }
            let [x, y, w, _] = self.rect(&now).unwrap_or_else(|| panic!("{now} has the focus"));
            let [to_x, to_y, to_w, _] = self.rect(key).unwrap_or_else(|| panic!("no {key} on screen"));
            self.pad(match (to_y - y, to_x + to_w / 2.0 - x - w / 2.0) {
                (down, _) if down > 5.0 => Pad::Down,
                (down, _) if down < -5.0 => Pad::Up,
                (_, on) if on > 0.0 => Pad::Right,
                _ => Pad::Left,
            });
        }
        panic!("{key} can't be reached; stuck at {}", self.focus());
    }

    fn point(&self, key: &str) -> (f32, f32) {
        let [x, y, w, h] = self.rect(key).unwrap_or_else(|| panic!("no {key} on screen"));
        (x + w / 2.0, y + h / 2.0)
    }

    fn right_click(&mut self, key: &str) {
        let (x, y) = self.point(key);
        self.rt.pointer_move(x, y);
        self.rt.secondary_down(x, y);
        self.rt.secondary_up(x, y);
        self.pass(0.1);
    }

    fn side_button(&mut self, button: PointerButton) {
        self.rt.button_down(640.0, 400.0, button);
        self.rt.button_up(640.0, 400.0, button);
        self.pass(0.1);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(Key::Text(c.to_string()));
        }
    }

    fn focus(&self) -> String {
        self.rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key).unwrap_or_default()
    }

    fn scrolled(&self) -> f64 {
        self.rt.scroll_offset_f64(&self.rt.state.page().key()).map_or(0.0, |o| o.1)
    }

    fn play_next_up(&mut self) {
        self.rt.wheel(640.0, 600.0, -400.0);
        self.pass(1.0);
        self.click("next:series000s1e4");
        self.until("the episode's page", |t| {
            t.has("play") && *t.rt.state.page() == Page::Detail("series000s1e4".into())
        });
        self.click("play");
        self.until("playback", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing));
    }
}

#[test]
fn signing_in_with_a_password_leads_home() {
    let mut t = Test::start(false);
    t.until("the address field", |t| t.has("sign-in-address") && t.focus() == "sign-in-address");
    let address = t.server.address().to_owned();
    t.type_text(&address);
    t.press(Key::Enter);
    t.until("the server", |t| t.has("sign-in-password") && t.focus() == "sign-in-name");
    assert!(t.says("482913"), "the Quick Connect code shows");
    t.type_text("demo");
    t.press(Key::Enter);
    assert_eq!(t.focus(), "sign-in-password", "Enter goes on to the password");
    t.type_text("demo");
    t.press(Key::Enter);
    t.until("home", |t| t.rt.state.stage == Stage::Browsing && t.has("play"));
}

#[test]
fn a_remote_alone_gets_everywhere_and_back() {
    let mut t = Test::home();
    // From nothing focused, arrows find their way in and down to the first row.
    t.until("a first focus", |t| t.focus() == "play");
    t.press(Key::Down);
    assert!(t.focus().starts_with("resume:"), "{}", t.focus());
    t.press(Key::Right);
    let card = t.focus();
    assert!(card.starts_with("resume:"), "{card}");
    t.press(Key::Down);
    t.press(Key::Down);
    assert!(t.focus().starts_with("latest-"), "{}", t.focus());
    t.pass(0.6);
    let (card, scrolled) = (t.focus(), t.scrolled());
    assert!(scrolled > 100.0, "the page follows the focus: {scrolled}");

    t.press(Key::Enter);
    let id = card.rsplit(':').next().unwrap().to_owned();
    t.until("the page of the card", |t| *t.rt.state.page() == Page::Detail(id.clone()) && t.focus() == "play");
    assert_eq!(t.scrolled(), 0.0);
    t.press(Key::Escape);
    t.until("home as it was left", |t| *t.rt.state.page() == Page::Home && t.focus() == card);
    t.pass(0.3);
    assert!((t.scrolled() - scrolled).abs() < 2.0, "{} is not {scrolled}", t.scrolled());

    for _ in 0..20 {
        t.press(Key::Left);
    }
    assert!(t.focus().starts_with("rail-"), "the far left is the rail: {}", t.focus());
}

#[test]
fn a_long_library_only_builds_what_is_on_screen_and_keeps_its_place() {
    let mut t = Test::home();
    t.click("rail-page-library-library-movies");
    t.until("all films", |t| t.rt.state.shelf.as_ref().is_some_and(|s| s.cards.len() == 300 && !s.syncing));
    t.pass(0.2);
    let built = t.rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("movie"))).count();
    assert!((12..90).contains(&built), "{built} cards built");
    t.rt.wheel(640.0, 500.0, -3000.0);
    t.pass(1.5);
    let (y, first) = (
        t.scrolled(),
        t.rt.elements()
            .into_iter()
            .find(|e| {
                e.role == "button" && e.rect[1] > 100.0 && e.key.as_deref().is_some_and(|k| k.starts_with("movie"))
            })
            .unwrap()
            .key
            .unwrap(),
    );
    assert!(y > 1000.0, "{y}");
    t.click(&first);
    t.until("a film", |t| t.has("play"));
    t.press(Key::Escape);
    t.until("the library again", |t| t.has("grid"));
    t.pass(0.3);
    assert!((t.scrolled() - y).abs() < 2.0, "{} is not {y}", t.scrolled());

    // Filtering shows other films from the top.
    t.press(Key::Home);
    t.rt.wheel(640.0, 500.0, 9000.0);
    t.pass(1.5);
    t.click("filter-Favourites");
    t.until("favourites", |t| {
        t.rt.state.shelf.as_ref().is_some_and(|s| s.cards.len() < 300 && s.cards.iter().all(|c| c.favorite))
    });
}

#[test]
fn search_finds_while_typing_and_the_heart_sticks() {
    let mut t = Test::home();
    t.press(Key::Text("/".into()));
    t.until("the field", |t| t.focus() == "search-field");
    t.type_text("silent harb");
    t.until("the film", |t| {
        t.rt.state
            .results
            .as_ref()
            .is_some_and(|r| r.query == "silent harb" && r.items.first().is_some_and(|i| i.name == "Silent Harbour"))
    });
    t.pass(0.2);
    let hit = format!("result:{}", t.rt.state.results.as_ref().unwrap().items[0].id);
    t.click(&hit);
    t.until("its page", |t| t.has("favorite"));
    let id = hit.trim_start_matches("result:").to_owned();
    let before = t.server.is_favorite(&id);
    t.click("favorite");
    t.until("the heart", |t| {
        t.server.is_favorite(&id) != before && t.rt.state.detail.as_ref().unwrap().item.user_data.is_favorite != before
    });
    t.press(Key::Escape);
    t.until("the results again", |t| t.has("search-field") && t.has(&hit));
}

#[test]
fn watching_an_episode_from_controls_to_the_next_one() {
    let mut t = Test::home();
    t.play_next_up();
    assert!(t.has("player-toggle"));
    t.pass(4.0);
    assert!(!t.has("player-toggle"), "the controls leave by themselves");

    t.press(Key::Text(" ".into()));
    assert_eq!(t.player.last(), "paused true");
    assert!(t.has("player-toggle"));
    t.pass(4.0);
    assert!(t.has("player-toggle"), "paused, they stay");
    t.press(Key::Text(" ".into()));
    t.player.set(|s| s.time = 200.0);
    t.press(Key::Right);
    assert_eq!(t.player.last(), "seek 210 true");

    // The scrub bar shows what is under the pointer, follows it loosely and lands exactly.
    let [x, y, w, h] = t.rect("player-scrub").unwrap();
    t.rt.pointer_move(x + w * 0.4, y + h / 2.0);
    t.pass(0.1);
    assert!(t.has("preview-picture") && t.says("A map") && t.says("18:00"));
    // Without a renderer nothing is ever decoded, so that it is asked for is all to see here.
    t.until("the sheet it is on", |t| t.server.count("GET /Videos/series000s1e4/Trickplay/320/1.jpg") == 1);
    t.rt.pointer_move(x + w * 0.4, y - 300.0);
    t.pass(0.1);
    assert!(!t.has("preview"));
    t.rt.pointer_move(x + w * 0.2, y + h / 2.0);
    t.rt.pointer_down(x + w * 0.2, y + h / 2.0);
    t.rt.frame(0.016);
    t.rt.pointer_move(x + w * 0.5, y + h / 2.0);
    t.rt.frame(0.016);
    assert_eq!(t.player.last(), "seek 1350 false");
    t.rt.pointer_up(x + w * 0.5, y + h / 2.0);
    t.rt.frame(0.016);
    assert_eq!(t.player.last(), "seek 1350 true");

    t.click("player-subtitles");
    assert!(t.has("player-menu"));
    t.click("track-1");
    assert_eq!(t.player.last(), "select Subtitle Some(1)");
    assert!(!t.has("player-menu"));

    t.player.set(|s| s.time = 2690.0);
    t.until("the next one on offer", |t| t.has("next-episode"));
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the next episode", |t| {
        t.rt.state.watching.as_ref().is_some_and(|w| w.id == "series000s1e5" && w.status.phase == Phase::Playing)
    });
    t.press(Key::Escape);
    assert!(t.rt.state.watching.is_none());
    assert_eq!(t.player.last(), "stop");
    let server = &t.server;
    let start = Instant::now();
    while server.posted("/Sessions/Playing/Stopped").len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(5), "both stops are reported");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_file_that_will_not_play_is_converted_before_giving_up() {
    let mut t = Test::home();
    t.play_next_up();
    t.player.set(|s| s.phase = Phase::Failed("no decoder".into()));
    t.until("the second attempt", |t| {
        t.rt.state.watching.as_ref().is_some_and(|w| w.converting && w.status.phase == Phase::Playing)
    });
    t.player.set(|s| s.phase = Phase::Failed("no decoder".into()));
    t.until("the reason", |t| t.says("no decoder") && t.has("retry"));
    t.click("player-back");
    assert!(t.rt.state.watching.is_none());
}

#[test]
fn a_converted_video_changes_its_sound_and_subtitles_where_it_is() {
    let mut t = Test::home();
    t.play_next_up();
    t.player.set(|s| s.phase = Phase::Failed("no decoder".into()));
    let playing = |t: &Test| t.rt.state.watching.as_ref().is_some_and(|w| w.converting && !w.is_waiting());
    t.until("the converted video", playing);
    t.player.set(|s| s.time = 600.0);
    t.pass(0.1);

    // Subtitles that come as files are the player's to show.
    t.press(Key::Text("s".into()));
    assert_eq!(t.player.last(), "select Subtitle Some(1)");
    t.press(Key::Text("s".into()));
    assert_eq!(t.player.last(), "select Subtitle Some(2)");

    // Another sound needs another video, which goes on in the same place with the same subtitles.
    t.press(Key::Text(" ".into()));
    t.click("player-audio");
    assert!(t.says("German - Dolby Digital 5.1"));
    t.click("stream-2");
    t.until("the German sound", |t| playing(t) && t.player.did_last(3).contains(&"load at 600".into()));
    assert_eq!(t.player.last(), "paused true", "it was paused before");
    let chosen = |t: &Test, kind| {
        let choices = t.rt.state.watching.as_ref().unwrap().choices(kind);
        choices.into_iter().find(|c| c.selected).map(|c| c.label)
    };
    assert_eq!(chosen(&t, TrackKind::Audio).unwrap(), "German - Dolby Digital 5.1");
    assert_eq!(chosen(&t, TrackKind::Subtitle).unwrap(), "German - SUBRIP");
    t.until("the end of the old one", |t| t.server.count("DELETE /Videos/ActiveEncodings") == 1);

    // So do subtitles only the server can draw, and getting rid of them again.
    t.click("player-subtitles");
    t.click("stream-5");
    t.until("French subtitles", |t| playing(t) && chosen(t, TrackKind::Subtitle).as_deref() == Some("French - DVDSUB"));
    assert_eq!(chosen(&t, TrackKind::Audio).unwrap(), "German - Dolby Digital 5.1");
    t.click("player-subtitles");
    t.click("track-off");
    t.until("no subtitles", |t| playing(t) && chosen(t, TrackKind::Subtitle).is_none());

    // A server that is gone leaves what is playing alone.
    t.server.set_online(false);
    t.click("player-audio");
    t.click("stream-1");
    t.until("word of it", |t| playing(t) && t.rt.state.notice.is_some());
    assert!(t.rt.state.watching.as_ref().unwrap().error.is_none());
    assert_eq!(chosen(&t, TrackKind::Audio).unwrap(), "German - Dolby Digital 5.1");
    assert_eq!(t.server.posted("/Sessions/Playing").len(), 2, "the original and the converted one, no more");
}

#[test]
fn a_collection_and_a_person_lead_to_their_titles() {
    let mut t = Test::home();
    t.click("rail-page-library-library-collections");
    t.until("the collections", |t| t.has("collection0"));
    t.pass(0.2);
    t.click("collection0");
    t.until("its titles", |t| t.has("title:movie00031") && t.has("title:series002"));
    assert!(t.says("In this collection"));
    // A remote gets to them, without a play button to start from.
    assert_eq!(t.focus(), "favorite");
    t.press(Key::Down);
    assert!(t.focus().starts_with("title:"), "{}", t.focus());
    t.press(Key::Enter);
    t.until("one of them", |t| t.has("play") && *t.rt.state.page() != Page::Detail("collection0".into()));
    t.press(Key::Escape);
    t.until("the collection again", |t| t.has("title:movie00031") && t.focus().starts_with("title:"));

    t.press(Key::Text("/".into()));
    t.until("the field", |t| t.focus() == "search-field");
    t.type_text("okafor");
    t.until("the person", |t| t.has("result:person1"));
    t.pass(0.2);
    t.click("result:person1");
    t.until("their films", |t| t.says("Films and series") && t.has("title:movie00000"));
    assert!(!t.has("watched") && t.has("favorite"), "a person can't be watched");
}

#[test]
fn sound_settings_reach_the_player_and_stay() {
    let mut t = Test::home();
    let device = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
    t.player.set(|s| s.devices = [device("wasapi/{1}", "Speakers"), device("wasapi/{2}", "Living room")].into());
    t.click("rail-page-settings");
    t.until("the devices", |t| t.says("Living room"));
    t.rt.state.configure(|c| c.passthrough = vec!["dts".into()]);
    for (key, sent) in [
        ("device-Living room", r#"device: "wasapi/{2}""#),
        ("speakers-5.1", "speakers: 6"),
        ("passthrough-Dolby Digital", r#"["dts", "ac3"]"#),
        ("passthrough-DTS", r#"["ac3"]"#),
    ] {
        t.show(key);
        t.click(key);
        assert!(t.player.last().contains(sent), "{key}: {}", t.player.last());
    }
    // Unplugged, it is still the one to go back to.
    t.player.set(|s| s.devices = [device("wasapi/{1}", "Speakers")].into());
    t.until("word of it", |t| t.says("Not connected"));
    assert_eq!(t.rt.state.config.audio_device, "wasapi/{2}");

    t.rt.wheel(640.0, 400.0, 9000.0);
    t.click("rail-page-home");
    t.until("home", |t| t.has("play"));
    t.play_next_up();
    t.click("player-audio");
    t.click("audio-delay-more");
    t.click("audio-delay-more");
    assert!(t.player.last().contains("audio_delay: 0.1") && t.says("+0.10 s"), "{}", t.player.last());
    t.click("audio-delay-less");
    t.click("audio-delay-less");
    assert!(t.player.last().contains("audio_delay: 0.0") && t.says("0 s"));
}

#[test]
fn subtitles_take_their_look_from_the_settings_and_their_timing_from_the_video() {
    let mut t = Test::home();
    t.click("rail-page-settings");
    for (key, sent) in [
        ("subtitle-size-Large", "subtitle_size: 1.3"),
        ("subtitle-place-Top", "subtitle_position: 8"),
        ("subtitle-font-Georgia", r#"subtitle_font: "Georgia""#),
        ("subtitle-color-Yellow", r##"subtitle_color: "#FFE44D""##),
        ("subtitle-box-On", "subtitle_box: true"),
    ] {
        t.show(key);
        t.click(key);
        assert!(t.player.last().contains(sent), "{key}: {}", t.player.last());
    }
    t.click("rail-page-home");
    t.until("home", |t| t.has("play"));
    t.rt.wheel(640.0, 400.0, 9000.0);
    t.play_next_up();
    t.click("player-subtitles");
    assert!(!t.has("subtitle-delay"), "nothing to move while they are off");
    t.click("track-1");
    t.click("player-subtitles");
    t.click("subtitle-delay-less");
    assert_eq!(t.player.last(), "subtitles -0.1");
    t.press(Key::Text("h".into()));
    t.press(Key::Text("h".into()));
    assert_eq!(t.player.last(), "subtitles 0.1");
    assert!(t.says("Subtitles +0.10 s"));
    t.press(Key::Text("n".into()));
    t.until("the next episode", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.id == "series000s1e5"));
    assert_eq!(t.rt.state.watching.as_ref().unwrap().subtitle_delay, 0.0, "another file, another timing");
}

#[test]
fn the_screen_fits_the_video_only_in_full_screen_and_when_told_to() {
    let mut t = Test::home();
    let asked = |t: &Test| t.screen.0.lock().unwrap().0;
    t.play_next_up();
    t.player.set(|s| s.fps = 23.976);
    t.rt.state.full.set(true);
    t.rt.state.fit_screen();
    assert_eq!(asked(&t), None, "off until it is turned on");
    t.rt.state.configure(|c| c.match_refresh_rate = true);
    t.pass(0.1);
    assert_eq!(asked(&t), None, "in a window");
    let step = |t: &mut Test, dark: bool| {
        t.screen.0.lock().unwrap().1 = dark;
        t.rt.state.full.set(true);
        t.rt.state.watching.as_mut().unwrap().status = t.player.status();
        t.rt.state.fit_screen();
    };
    step(&mut t, true);
    assert_eq!((asked(&t), &*t.player.last()), (Some(23.976), "paused true"), "nothing is missed in the dark");
    step(&mut t, false);
    assert_eq!(t.player.last(), "paused false");
    t.player.set(|s| (s.fps, s.phase) = (0.0, Phase::Loading));
    step(&mut t, false);
    assert_eq!(asked(&t), Some(23.976), "it stays between episodes");
    t.press(Key::Escape);
    t.pass(0.1);
    assert_eq!(asked(&t), None);
}

#[test]
fn a_collection_plays_through_and_its_queue_can_be_changed() {
    let mut t = Test::home();
    t.click("rail-page-library-library-collections");
    t.until("the collections", |t| t.has("collection1"));
    t.click("collection1");
    t.until("the collection", |t| t.has("shuffle"));
    t.click("play");
    let now = |t: &Test| t.rt.state.watching.as_ref().map(|w| w.id.clone()).unwrap_or_default();
    t.until("the first", |t| {
        now(t) == "movie00007"
            && t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing && w.playback.is_some())
    });
    t.click("player-queue");
    assert!(t.says("1 of 4"));
    t.click("queue-out-1");
    assert!(t.says("1 of 3"));
    t.click("queue-repeat");
    t.click("player-next");
    t.until("the third film", |t| {
        now(t) == "movie00107"
            && t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing && w.playback.is_some())
    });
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the last", |t| {
        now(t) == "movie00157"
            && t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing && w.playback.is_some())
    });
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the first again", |t| now(t) == "movie00007");
    t.click("player-queue");
    t.click("queue-shuffle");
    assert_eq!(t.rt.state.queue.as_ref().unwrap().at, 0);
    t.press(Key::Escape);
    t.press(Key::Escape);
    assert!(t.rt.state.queue.is_none());
    t.until("the collection again", |t| t.has("shuffle"));
}

#[test]
fn a_playlist_is_made_from_a_film_reordered_and_played() {
    let mut t = Test::home();
    t.click("rail-page-library-library-movies");
    t.until("the films", |t| t.rt.state.shelf.as_ref().is_some_and(|s| !s.cards.is_empty()));
    let film = t.rt.state.shelf.as_ref().unwrap().cards[0].id.clone();
    t.click(&film);
    t.until("the film", |t| t.has("add-to-playlist"));
    t.click("add-to-playlist");
    t.until("the known ones", |t| t.has("add-to-playlist0"));
    t.press(Key::Escape);
    assert!(!t.has("add-to") && *t.rt.state.page() == Page::Detail(film.clone()), "only the dialog went");
    t.click("add-to-playlist");
    t.until("the name", |t| t.focus() == "add-to-name");
    t.type_text("For later");
    t.press(Key::Enter);
    t.until("the word", |t| t.says("Added to For later"));
    assert_eq!(t.server.playlist("For later"), [film.as_str()]);

    t.click("rail-page-library-library-playlists");
    t.until("the playlists", |t| t.has("playlist0"));
    t.click("playlist0");
    t.until("its films", |t| t.has("track-down-0"));
    t.click("track-down-0");
    t.click("track-out-2");
    let wanted = ["series001s1e2", "movie00005", "movie00005"];
    t.until("the server to know", |t| t.server.playlist("Rainy Sundays") == wanted);
    t.click("play-track-1");
    t.until("the second", |t| {
        t.rt.state.watching.as_ref().is_some_and(|w| w.id == "movie00005" && w.playback.is_some())
    });
    assert_eq!(t.rt.state.queue.as_ref().map(|q| (q.at, q.items.len())), Some((1, 3)));
}

#[test]
fn trailers_play_and_extras_have_a_shelf() {
    let mut t = Test::home();
    t.press(Key::Text("/".into()));
    t.until("the field", |t| t.focus() == "search-field");
    t.type_text("amber observatory");
    t.until("the film", |t| t.has("result:movie00001"));
    t.click("result:movie00001");
    t.until("its extras", |t| t.has("trailer") && t.rt.state.detail.as_ref().is_some_and(|d| d.extras.len() == 3));
    t.click("trailer");
    t.until("the trailer", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.id == "extra0" && w.playback.is_some()));
    t.press(Key::Escape);
    t.show("extra:extra2");
    assert!(t.says("Deleted scene"));
    t.click("extra:extra2");
    t.until("the scene", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.id == "extra2"));
}

#[test]
fn a_library_is_narrowed_down_and_stays_so() {
    let mut t = Test::home();
    t.click("rail-page-library-library-movies");
    let cards = |t: &Test| t.rt.state.shelf.as_ref().map_or(0, |s| s.cards.len());
    t.until("the whole library", |t| cards(t) == 300 && t.rt.state.shelf.as_ref().is_some_and(|s| !s.syncing));
    t.click("filters");
    t.click("genre-Drama");
    t.until("dramas", |t| (1..300).contains(&cards(t)));
    let dramas = cards(&t);
    t.click("decade-2010");
    t.until("fewer", |t| cards(t) < dramas);
    let few = cards(&t);
    t.click("genre-Drama");
    t.until("more again", |t| cards(t) > few);
    t.click("rail-page-home");
    t.click("rail-page-library-library-movies");
    t.until("the library as it was", |t| cards(t) > few && cards(t) < 300);
    assert!(t.says("Filters (1)"));
    t.click("filters-clear");
    t.until("everything", |t| cards(t) == 300);
}

#[test]
fn the_systems_media_controls_show_what_plays_and_work() {
    let mut t = Test::home();
    assert!(t.controls.shown().is_none());
    t.play_next_up();
    t.until("the picture", |t| t.controls.shown().is_some_and(|n| n.picture.is_some()));
    let shown = t.controls.shown().unwrap();
    assert!(shown.subtitle.ends_with("S1 E4") && shown.has_next && !shown.paused, "{shown:?}");
    t.controls.press(Press::Pause);
    t.until("the pause", |t| t.controls.shown().is_some_and(|n| n.paused));
    // The same key once more, by way of the window.
    t.press(Key::Media(rune::MediaKey::PlayPause));
    assert!(t.controls.shown().unwrap().paused, "one press, one pause");
    std::thread::sleep(Duration::from_millis(450));
    t.press(Key::Media(rune::MediaKey::PlayPause));
    assert!(!t.controls.shown().unwrap().paused);
    t.controls.press(Press::Seek(90.0));
    t.until("the skip", |t| t.player.last() == "seek 90 true");
    std::thread::sleep(Duration::from_millis(450));
    t.controls.press(Press::Stop);
    t.until("the end", |t| t.rt.state.watching.is_none());
    t.pass(0.1);
    assert!(t.controls.shown().is_none());
}

#[test]
fn music_plays_below_the_pages_with_its_words_and_queue() {
    let mut t = Test::home();
    t.click("rail-page-library-library-music");
    t.until("the albums", |t| t.has("album00"));
    t.click("album00");
    t.until("its songs", |t| t.has("play-track-2"));
    t.click("play-track-2");
    let song = |t: &Test| t.rt.state.watching.as_ref().filter(|w| w.playback.is_some()).map(|w| w.id.clone());
    t.until("the third song", |t| song(t).as_deref() == Some("album00song03"));
    assert!(t.has("music-bar") && t.has("play-track-2"), "the page is still there");
    assert_eq!(t.rt.state.queue.as_ref().map(|q| (q.at, q.items.len())), Some((2, 9)));
    t.until("the controls outside", |t| {
        t.controls.shown().is_some_and(|n| n.music && n.subtitle == "The Harbour Lights")
    });

    // The keys still belong to the page.
    t.press(Key::Escape);
    t.until("the albums again", |t| t.has("album00"));
    assert!(song(&t).is_some());
    t.click("music-toggle");
    t.until("the pause", |t| t.rt.state.watching.as_ref().unwrap().status.paused);
    t.click("music-toggle");

    t.click("music-open");
    t.until("the words", |t| t.has("lyric-3"));
    t.click("lyric-3");
    assert_eq!(t.player.last(), "seek 20 true");
    t.until("the line", |t| t.rt.state.watching.as_ref().unwrap().line_now() == Some(3));
    t.click("music-queue");
    t.click("queue-5");
    t.until("the sixth song", |t| song(t).as_deref() == Some("album00song06"));
    t.press(Key::Escape);
    assert!(t.has("music-bar") && !t.has("music-page"));
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the seventh", |t| song(t).as_deref() == Some("album00song07"));

    // Songs from the whole library, then a film, which takes over.
    t.click("part-Songs");
    t.until("the songs", |t| t.has("song-1") && !t.rt.state.shelf.as_ref().unwrap().syncing);
    t.click("song-1");
    let second = t.rt.state.shelf.as_ref().unwrap().cards[1].id.clone();
    t.until("the second", |t| song(t).as_ref() == Some(&second));
    assert!(t.rt.state.queue.as_ref().unwrap().items.len() > 100);
    t.click("part-Artists");
    t.until("the artists", |t| t.has("artist1"));
    t.click("artist1");
    t.until("the artist", |t| t.has("title:album10") && t.has("mix"));
    t.click("mix");
    t.until("the mix", |t| t.rt.state.queue.as_ref().is_some_and(|q| q.items.len() == 12));
    t.click("rail-page-home");
    t.until("home", |t| t.has("play"));
    t.click("play");
    t.until("the film", |t| t.has("player") && !t.has("music-bar"));
}

#[test]
fn channels_can_be_watched_looked_up_and_recorded() {
    let mut t = Test::home();
    t.click("rail-page-live");
    t.until("the channels", |t| t.has("channel-channel00"));
    t.click("love-channel02");
    t.until("the heart", |t| t.server.is_favorite("channel02"));
    t.click("channel-channel01");
    let channel = |t: &Test| t.rt.state.watching.as_ref().filter(|w| w.playback.is_some()).map(|w| w.id.clone());
    t.until("the second channel", |t| channel(t).as_deref() == Some("channel01") && t.has("player-programme"));
    assert!(!t.has("player-scrub") && !t.has("player-speed") && !t.has("player-on-10"));
    let reported = |t: &Test, what: &str| t.server.posted(&format!("/Sessions/Playing{what}"));
    t.until("the report", |t| !reported(t, "").is_empty());
    assert_eq!(reported(&t, "")[0]["LiveStreamId"], "live-session1");

    // There is nothing to seek in, and Page Down is the next channel.
    let before = t.player.last();
    t.press(Key::Right);
    assert_eq!(t.player.last(), before);
    t.press(Key::PageDown);
    t.until("the third channel", |t| channel(t).as_deref() == Some("channel02"));
    t.until("the end of the second", |t| !reported(t, "/Stopped").is_empty());
    assert_eq!(reported(&t, "/Stopped")[0]["LiveStreamId"], "live-session1");
    // The player can't take it as it is: the server has to let go of it before it converts.
    t.player.set(|s| s.phase = Phase::Failed("no".into()));
    t.until("letting go", |t| t.server.posted("/LiveStreams/Close") == ["live-session2"]);
    t.until("the converted one", |t| channel(t).as_deref() == Some("channel02"));
    t.press(Key::Escape);
    t.until("the channels again", |t| t.has("channel-channel00"));

    t.click("live-Guide");
    let show = |t: &Test, n: usize| {
        let guide = t.rt.state.live.guide.as_ref().unwrap();
        format!("show-{}", guide.channels[0].shows[n].item.id)
    };
    t.until("the guide", |t| t.has(&show(t, 1)));
    let next = show(&t, 1);
    t.click(&next);
    t.until("the dialog", |t| t.has("show"));
    t.click("show-record");
    t.until("the mark", |t| t.says("Will be recorded") && t.says("Don't record"));
    t.click("show-series");
    t.until("the series", |t| t.says("Don't record the series"));
    t.click("show-first");
    assert!(!t.has("show"));
    let from = t.rt.state.live.guide.as_ref().unwrap().from;
    t.click("guide-later");
    t.until("later", |t| t.rt.state.live.guide.as_ref().unwrap().from > from);
    t.click("guide-day-Tomorrow");
    t.until("tomorrow", |t| t.rt.state.live.guide.as_ref().unwrap().from - from >= 24 * 3600);

    t.click("live-Scheduled");
    t.until("both", |t| t.says("Programmes") && t.says("Every episode on Harbour One"));
    let cancel = |t: &Test| {
        t.rt.elements().into_iter().filter_map(|e| e.key.map(|k| k.to_string())).find(|k| k.starts_with("cancel-"))
    };
    let key = cancel(&t).unwrap();
    t.click(&key);
    t.until("one less", |t| !t.has(&key) && cancel(t).is_some());
    t.click("live-Recordings");
    t.until("the recordings", |t| t.has("recording-recording1"));
    t.click("recording-recording1");
    t.until("its page", |t| t.has("play"));
}

#[test]
fn another_device_can_take_over_and_be_told_what_to_do() {
    use jellyvision_testserver::json;
    let mut t = Test::home();
    // The line to the server is up a moment after signing in.
    t.until("the line", |t| t.server.call("Other", json!(null)) == 1);
    t.until("the announcement", |t| !t.server.posted("/Sessions/Capabilities/Full").is_empty());
    let watched = |t: &Test| t.rt.state.watching.as_ref().filter(|w| w.playback.is_some()).map(|w| w.id.clone());
    t.server.call(
        "Play",
        json!({ "ItemIds": ["movie00004", "movie00009"], "PlayCommand": "PlayNow", "StartPositionTicks": 600_000_000 }),
    );
    t.until("the film", |t| watched(t).as_deref() == Some("movie00004"));
    t.until("the start", |t| t.player.did_last(9).contains(&"load at 60".to_owned()));
    let general = |t: &Test, name: &str, arguments: jellyvision_testserver::Value| {
        t.server.call("GeneralCommand", json!({ "Name": name, "Arguments": arguments }));
    };
    general(&t, "SetVolume", json!({ "Volume": "35" }));
    general(&t, "SetAudioStreamIndex", json!({ "Index": "2" }));
    t.until("the German sound", |t| t.player.did_last(9).contains(&"select Audio Some(2)".to_owned()));
    t.until("a report of both", |t| {
        let told = t.server.posted("/Sessions/Playing/Progress");
        told.last().is_some_and(|r| r["VolumeLevel"] == 35 && r["AudioStreamIndex"] == 2)
    });
    t.server.call("Playstate", json!({ "Command": "Pause" }));
    t.until("the pause", |t| t.rt.state.watching.as_ref().unwrap().status.paused);
    t.server.call("Play", json!({ "ItemIds": ["movie00007"], "PlayCommand": "PlayNext" }));
    t.until("one more", |t| t.rt.state.queue.as_ref().is_some_and(|q| q.items.len() == 3));
    t.server.call("Playstate", json!({ "Command": "NextTrack" }));
    t.until("the one put in between", |t| watched(t).as_deref() == Some("movie00007"));
    t.server.call("Playstate", json!({ "Command": "Stop" }));
    t.until("the end", |t| t.rt.state.watching.is_none());
    general(&t, "DisplayMessage", json!({ "Header": "Kitchen", "Text": "Dinner" }));
    t.until("the message", |t| t.says("Kitchen: Dinner"));
    // Watched elsewhere.
    general(&t, "DisplayContent", json!({ "ItemId": "movie00011" }));
    t.until("the page", |t| *t.rt.state.page() == Page::Detail("movie00011".into()) && t.has("watched"));
    let data = json!([{ "ItemId": "movie00011", "Played": true }]);
    t.server.call("UserDataChanged", json!({ "UserId": "user1", "UserDataList": data }));
    t.until("the mark", |t| t.rt.state.detail.as_ref().is_some_and(|d| d.item.user_data.played));

    // The other way round.
    t.click("cast");
    t.until("the television", |t| t.has("cast-play-session-tv"));
    t.click("cast-play-session-tv");
    t.until("it to play there", |t| t.has("cast-toggle-session-tv"));
    t.click("cast-toggle-session-tv");
    t.until("the pause there", |t| {
        let c = t.rt.state.casting.as_ref().unwrap();
        c.devices.as_ref().unwrap()[0].play_state.is_paused
    });
    t.click("cast-louder-session-tv");
    t.until("70 percent", |t| t.says("70 %"));
    t.press(Key::Escape);
    assert!(!t.has("cast-close"));
}

/// What was asked of the group under this name.
fn asked(t: &Test, what: &str) -> usize {
    t.server.count(&format!("POST /SyncPlay/{what}"))
}

fn paused(t: &Test) -> bool {
    t.rt.state.watching.as_ref().is_some_and(|w| w.status.paused)
}

#[test]
fn a_group_starts_pauses_and_waits_as_one() {
    use jellyvision_testserver::json;
    let mut t = Test::home();
    t.until("the line", |t| t.server.call("Other", json!(null)) == 1);
    t.play_next_up();
    t.player.set(|s| s.time = 300.0);
    t.pass(0.1);
    t.click("player-together");
    t.until("the groups", |t| t.says("Film night"));
    t.press(Key::Escape);
    assert!(!t.has("together") && t.rt.state.watching.is_some(), "only the dialog closes");
    t.click("player-together");
    t.until("the button", |t| t.has("together-new"));
    t.click("together-new");
    // What played goes on, for everybody: loaded again, and held until the group starts it.
    t.until("the group to play", |t| {
        t.rt.state.is_shared() && t.server.group().is_some_and(|g| g.0 == "Playing") && !paused(t)
    });
    assert!(t.player.did_last(9).contains(&"load at 300".to_owned()));
    let did = t.player.did_last(9);
    let held = did.iter().position(|d| d == "paused true").unwrap();
    assert!(did[..held].contains(&"paused false".to_owned()), "held first, then started: {did:?}");
    t.server.other("Ada", "Join", &json!({ "GroupId": "group1" }));
    t.until("Ada", |t| t.says("Ada joined the group"));

    t.server.other("Ada", "Pause", &json!(null));
    t.until("Ada's pause", paused);
    // Pressed here, it goes to the group, and comes back as an order.
    t.press(Key::Text(" ".into()));
    t.until("the start for both", |t| !paused(t));
    assert_eq!(asked(&t, "Unpause"), 1);
    t.server.other("Ada", "Seek", &json!({ "PositionTicks": 12_000_000_000_i64 }));
    t.until("the jump", |t| t.player.did_last(9).contains(&"seek 1200 true".to_owned()));
    t.until("both to go on", |t| t.server.group().unwrap().0 == "Playing" && !paused(t));

    // A bit behind is made up for by playing faster, a lot by a jump.
    let behind = |t: &Test, by: f64| {
        let now = t.server.group().unwrap().1;
        t.player.set(|s| s.time = now - by);
    };
    behind(&t, 1.0);
    t.until("more speed", |t| t.player.last() == "speed 1.25");
    behind(&t, 0.0);
    t.until("the usual speed", |t| t.player.last() == "speed 1");
    behind(&t, 60.0);
    t.until("the jump ahead", |t| t.player.last().starts_with("seek 12"));

    // Out of data for a while: the others wait.
    let ready = asked(&t, "Ready");
    t.player.set(|s| s.buffering = true);
    t.until("word of it", |t| asked(t, "Buffering") == 1 && t.server.group().unwrap().0 == "Waiting");
    let now = t.server.group().unwrap().1;
    t.player.set(|s| (s.buffering, s.time) = (false, now));
    t.until("everybody to go on", |t| asked(t, "Ready") > ready && t.server.group().unwrap().0 == "Playing");
}

#[test]
fn one_can_leave_and_come_back_while_the_group_goes_on() {
    use jellyvision_testserver::json;
    let mut t = Test::home();
    t.until("the line", |t| t.server.call("Other", json!(null)) == 1);
    let film =
        |id: &str| json!({ "PlayingQueue": [id, "movie00009"], "PlayingItemPosition": 0, "StartPositionTicks": 0 });
    t.server.other("Ada", "SetNewQueue", &film("movie00004"));
    t.server.other("Ada", "Unpause", &json!(null));
    t.rt.state.meet_for_test();
    t.until("the group", |t| t.has("together-join-group1"));
    t.click("together-join-group1");
    let watched = |t: &Test| t.rt.state.watching.as_ref().filter(|w| w.playback.is_some()).map(|w| w.id.clone());
    t.until("the film", |t| watched(t).as_deref() == Some("movie00004") && !paused(t));
    t.until("the group to go on", |t| t.server.group().unwrap().0 == "Playing");

    t.press(Key::Escape);
    assert!(t.rt.state.watching.is_none());
    t.until("word of it", |t| asked(t, "SetIgnoreWait") == 1);
    assert_eq!(t.server.group().unwrap().0, "Playing", "without this device");
    // What the others go on to doesn't pull anybody back.
    t.server.other("Ada", "SetNewQueue", &film("movie00005"));
    t.until("the news", |t| t.says("Film night is watching"));
    assert!(t.rt.state.watching.is_none());
    t.server.other("Ada", "Unpause", &json!(null));
    t.click("together-chip");
    t.click("together-along");
    t.until("the other film", |t| watched(t).as_deref() == Some("movie00005") && !paused(t));

    // At the end the group goes on, once, and is through after the last.
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the next", |t| watched(t).as_deref() == Some("movie00009") && !paused(t));
    assert_eq!(asked(&t, "NextItem"), 1);
    t.player.set(|s| s.phase = Phase::Ended);
    t.until("the end", |t| t.rt.state.watching.is_none() && t.server.group().unwrap().0 == "Idle");
    assert!(t.rt.state.party.is_some(), "still together");
    // Played from here, it plays for all.
    t.server.other("Ada", "SetNewQueue", &film("movie00006"));
    t.until("one more", |t| watched(t).as_deref() == Some("movie00006"));
    t.press(Key::Escape);
    t.click("together-chip");
    t.click("together-leave");
    t.until("the way out", |t| t.rt.state.party.is_none());
    t.press(Key::Escape);
    assert!(!t.has("together-chip"));
    t.server.set_online(false);
}

#[test]
fn chapters_can_be_picked_and_stepped_through() {
    let mut t = Test::home();
    t.play_next_up();
    t.player.set(|s| s.time = 1000.0);
    t.click("player-chapters");
    assert!(t.says("15:00  A map") && t.says("1:00:00  Chapter 5"), "one without a name is counted");
    t.click("chapter-2");
    assert_eq!(t.player.last(), "seek 1800 true");
    assert!(!t.has("player-menu"));
    t.pass(0.1);
    t.press(Key::PageDown);
    assert_eq!(t.player.last(), "seek 2700 true");
    t.player.set(|s| s.time = 2000.0);
    t.pass(0.1);
    t.press(Key::PageUp);
    assert_eq!(t.player.last(), "seek 1800 true", "back to the start of this one");
    t.pass(0.1);
    t.press(Key::PageUp);
    assert_eq!(t.player.last(), "seek 900 true", "and then to the one before");
}

#[test]
fn an_idle_page_asks_for_no_more_frames() {
    let mut t = Test::home();
    t.pass(3.0);
    let start = Instant::now();
    while t.rt.next_wake().is_some_and(|w| w < Duration::from_secs(1)) {
        t.pass(0.1);
        assert!(start.elapsed() < Duration::from_secs(5), "home keeps waking up: {:?}", t.rt.next_wake());
    }
}

#[test]
fn a_controller_alone_signs_in_searches_and_plays() {
    let mut t = Test::start(false);
    t.until("the address field", |t| t.focus() == "sign-in-address");
    t.pad(Pad::South);
    assert!(t.has("typing"), "a field opens the keyboard on screen");
    // The address is long and changes with every run, so only its end goes in key by key.
    let address = t.server.address().to_owned();
    let (start, end) = address.split_at(address.len() - 3);
    t.type_text(start);
    for digit in end.chars() {
        let place = "1234567890".find(digit).unwrap();
        t.type_on_screen(&format!("type-0-{place}"));
    }
    assert_eq!(t.rt.state.sign_in.address.text, address);
    t.pad(Pad::Start);
    t.until("the server", |t| t.focus() == "sign-in-name");
    t.pad(Pad::South);
    for key in ["type-2-2", "type-1-2", "type-3-6", "type-1-8"] {
        t.type_on_screen(key);
    }
    assert_eq!(t.rt.state.sign_in.name.text, "demo");
    t.pad(Pad::LeftTrigger);
    t.type_on_screen("type-1-0");
    t.type_on_screen("type-1-0");
    assert_eq!(t.rt.state.sign_in.name.text, "demoQq", "a capital is for one letter");
    t.pad(Pad::West);
    t.pad(Pad::West);
    t.pad(Pad::Start);
    assert!(t.has("typing"), "the name is followed by the password");
    t.type_text("demo");
    assert!(t.says("••••") && t.rt.state.sign_in.password.text == "demo");
    t.pad(Pad::Start);
    t.until("home", |t| t.rt.state.stage == Stage::Browsing && t.focus() == "play");

    t.pad(Pad::North);
    assert!(*t.rt.state.page() == Page::Search && t.has("typing"));
    t.type_text("silent harb");
    t.until("results behind the keyboard", |t| {
        t.rt.state.results.as_ref().is_some_and(|r| r.query == "silent harb" && !r.items.is_empty())
    });
    t.pad(Pad::East);
    assert!(!t.has("typing") && *t.rt.state.page() == Page::Search);
    assert_eq!(t.focus(), "search-field");
    t.pad(Pad::Down);
    assert!(t.focus().starts_with("result:"), "{}", t.focus());
    t.pad(Pad::South);
    t.until("its page", |t| matches!(t.rt.state.page(), Page::Detail(_)) && t.focus() == "play");
    t.pad(Pad::South);
    t.until("playback", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing));
    t.pad(Pad::East);
    t.until("the page again", |t| t.rt.state.watching.is_none() && t.has("play"));
}

#[test]
fn a_controller_reaches_everything_in_the_player() {
    let mut t = Test::home();
    t.play_next_up();
    t.player.set(|s| s.time = 600.0);
    t.pass(0.1);
    t.pad(Pad::RightTrigger);
    assert_eq!(t.player.last(), "seek 630 true");
    t.pad(Pad::LookLeft);
    assert_eq!(t.player.last(), "seek 620 true");
    let volume = t.rt.state.config.volume;
    t.pad(Pad::LookDown);
    assert_eq!(t.player.last(), format!("volume {:.0}", volume - 5.0));
    t.pad(Pad::North);
    assert_eq!(t.player.last(), "select Audio Some(2)");
    t.pad(Pad::West);
    assert_eq!(t.player.last(), "select Subtitle Some(1)");
    t.pad(Pad::Start);
    assert_eq!(t.player.last(), "paused true");
    t.pad(Pad::LeftStick);
    assert!(t.rt.state.watching.as_ref().unwrap().status.muted);

    // The rest is on screen, and every bit of it can be walked to.
    t.pad(Pad::Down);
    assert_eq!(t.focus(), "player-toggle");
    let mut seen = Vec::new();
    for _ in 0..16 {
        seen.push(t.focus());
        t.pad(Pad::Right);
    }
    for key in ["player-back-10", "player-mute", "player-audio", "player-subtitles", "player-speed", "player-full"] {
        assert!(seen.iter().any(|s| s == key), "{key} is not among {seen:?}");
    }
    t.pad(Pad::RightStick);
    assert!(t.has("help"));
    t.pad(Pad::East);
    assert!(!t.has("help") && t.rt.state.watching.is_some(), "back only closes the list");
}

#[test]
fn the_shoulders_go_through_the_places_and_x_opens_a_titles_menu() {
    let mut t = Test::home();
    let places: Vec<Page> = crate::pages::places(&t.rt.state).into_iter().map(|p| p.0).collect();
    for place in places.iter().skip(1).chain(places.first()) {
        t.pad(Pad::RightShoulder);
        assert_eq!(t.rt.state.page(), place);
        t.until("the rail", |t| t.focus() == format!("rail-{}", place.key()));
    }
    t.pad(Pad::LeftShoulder);
    assert_eq!(*t.rt.state.page(), Page::Settings);
    t.pad(Pad::RightShoulder);

    t.until("the rail", |t| t.focus() == "rail-page-home");
    t.pad(Pad::Right);
    t.pad(Pad::Down);
    let card = t.focus();
    assert!(card.starts_with("resume:"), "{card}");
    t.pad(Pad::West);
    assert!(t.has("acts") && t.focus() == "act-first", "{}", t.focus());
    t.pad(Pad::LeftShoulder);
    assert_eq!(*t.rt.state.page(), Page::Home, "with a menu open, the page stays");
    t.pad(Pad::East);
    assert!(!t.has("acts") && t.focus() == card, "{}", t.focus());
}

#[test]
fn arrows_move_about_in_dialogs_and_out_of_fields() {
    let mut t = Test::home();
    t.press(Key::Text("/".into()));
    t.until("the search field", |t| t.focus() == "search-field");
    t.press(Key::Left);
    assert_eq!(t.focus(), "rail-page-search");
    t.press(Key::Right);
    assert_eq!(t.focus(), "search-field");
    t.rt.update(|s, tx| s.open(Page::Detail("movie00000".into()), tx));
    t.until("the film", |t| t.has("add-to-playlist") && t.focus() == "play");
    t.rt.update(|_, tx| tx.focus("add-to-playlist", true));
    t.pass(0.1);
    t.press(Key::Enter);
    t.until("the playlists", |t| t.focus() == "add-to-name" && t.has("add-to-create"));
    t.press(Key::Down);
    assert_eq!(t.focus(), "add-to-create");
    t.press(Key::Right);
    assert_eq!(t.focus(), "add-to-cancel");
    t.press(Key::Left);
    t.press(Key::Up);
    assert_eq!(t.focus(), "add-to-name");
    t.press(Key::Escape);
    assert!(!t.has("add-to") && matches!(t.rt.state.page(), Page::Detail(_)));
}

#[test]
fn a_mouse_alone_has_menus_pages_and_shelves() {
    let mut t = Test::home();
    let latest = t.rt.state.home.iter().flatten().find(|r| r.library == "library-movies").expect("new films");
    let film = latest.items.iter().find(|i| !i.user_data.played).expect("one not seen yet").id.clone();
    let card = format!("latest-library-movies:{film}");
    t.show(&card);
    t.right_click(&card);
    assert!(t.has("acts") && t.says("Mark as watched"));
    t.click("act-Mark as watched");
    assert!(!t.has("acts"));
    let watched = |t: &Test| {
        let rows = t.rt.state.home.iter().flatten();
        rows.flat_map(|r| r.items.iter()).any(|i| i.id == film && i.user_data.played)
    };
    t.until("the mark", watched);

    // Side buttons turn pages, and in a dialog they only close it.
    t.click(&card);
    let page = Page::Detail(film.clone());
    t.until("its page", |t| *t.rt.state.page() == page && t.has("add-to-playlist"));
    t.click("add-to-playlist");
    t.side_button(PointerButton::Back);
    assert!(!t.has("add-to") && *t.rt.state.page() == page);
    t.side_button(PointerButton::Back);
    assert_eq!(*t.rt.state.page(), Page::Home);
    t.side_button(PointerButton::Forward);
    assert_eq!(*t.rt.state.page(), page);
    t.side_button(PointerButton::Back);

    t.until("the shelf", |t| t.has("shelf-on-latest-library-movies"));
    t.show("shelf-on-latest-library-movies");
    let at = |t: &Test| t.rt.scroll_offset_f64("scroll-latest-library-movies").map_or(0.0, |o| o.0);
    t.click("shelf-on-latest-library-movies");
    t.pass(1.0);
    assert!(at(&t) > 300.0, "{}", at(&t));
    t.click("shelf-back-latest-library-movies");
    t.pass(1.0);
    assert_eq!(at(&t), 0.0);
}

#[test]
fn a_double_click_fills_the_screen_and_leaves_it_playing() {
    let mut t = Test::home();
    t.play_next_up();
    for _ in 0..2 {
        t.rt.pointer_move(640.0, 300.0);
        t.rt.pointer_down(640.0, 300.0);
        t.rt.pointer_up(640.0, 300.0);
        t.rt.frame(1.0 / 60.0);
    }
    assert_eq!(format!("{:?}", t.rt.take_full_screen_request()), "Some(Toggle)");
    assert_eq!(t.player.last(), "paused false");
}

#[test]
fn the_keyboard_has_a_key_for_all_of_it() {
    let mut t = Test::home();
    let alt = |t: &mut Test, key: Key| {
        t.rt.key(KeyEvent { key, mods: Mods { alt: true, ..Default::default() } });
        t.pass(0.1);
    };
    t.press(Key::Command(','));
    assert_eq!(*t.rt.state.page(), Page::Settings);
    alt(&mut t, Key::Left);
    assert_eq!(*t.rt.state.page(), Page::Home);
    alt(&mut t, Key::Right);
    assert_eq!(*t.rt.state.page(), Page::Settings);
    t.press(Key::Function(1));
    assert!(t.has("help"));
    t.press(Key::Text("/".into()));
    assert_eq!(*t.rt.state.page(), Page::Settings, "the page under a dialog is out of reach");
    t.press(Key::Escape);
    assert!(!t.has("help") && *t.rt.state.page() == Page::Settings);
    t.press(Key::BrowserBack);
    t.until("home", |t| *t.rt.state.page() == Page::Home && t.has("play"));

    t.play_next_up();
    t.press(Key::Text("3".into()));
    assert_eq!(t.player.last(), "seek 810 true");
    t.press(Key::Home);
    assert_eq!(t.player.last(), "seek 0 true");
    t.press(Key::Text(">".into()));
    assert_eq!(t.player.last(), "speed 1.25");
    t.press(Key::Text("?".into()));
    assert!(t.has("help"));
    t.press(Key::Text(" ".into()));
    assert!(!t.has("help"), "Space presses Close, which has the focus");
    assert_eq!(t.player.last(), "speed 1.25", "and doesn't reach the player");
}

#[test]
fn a_mouse_alone_signs_in_and_searches() {
    let mut t = Test::start(false);
    t.until("the address field", |t| t.has("sign-in-address-keys"));
    let address = t.server.address().to_owned();
    t.type_text(&address[..address.len() - 1]);
    t.click("sign-in-address-keys");
    let last = "1234567890".find(address.chars().last().unwrap()).unwrap();
    t.click(&format!("type-0-{last}"));
    assert_eq!(t.rt.state.sign_in.address.text, address);
    t.click("type-done");
    t.until("the server", |t| t.has("sign-in-name-keys") && !t.has("typing"));
    let demo = ["type-2-2", "type-1-2", "type-3-6", "type-1-8"];
    t.click("sign-in-name-keys");
    demo.iter().for_each(|key| t.click(key));
    t.click("type-done");
    demo.iter().for_each(|key| t.click(key));
    assert_eq!((&*t.rt.state.sign_in.name.text, &*t.rt.state.sign_in.password.text), ("demo", "demo"));
    t.click("type-done");
    t.until("home", |t| t.rt.state.stage == Stage::Browsing && t.has("play"));
    t.click("rail-page-search");
    t.click("search-field-keys");
    t.click("type-2-1");
    t.click("type-1-7");
    assert_eq!(t.rt.state.query.text, "si");
    t.click("type-done");
    t.until("results", |t| t.rt.state.results.as_ref().is_some_and(|r| r.query == "si" && !r.items.is_empty()));
    assert!(!t.has("typing") && *t.rt.state.page() == Page::Search);
}

#[test]
fn another_version_of_a_title_can_be_picked_before_and_while_it_plays() {
    let mut t = Test::home();
    t.rt.update(|ui, tx| ui.open(Page::Detail("movie00006".into()), tx));
    t.until("the versions", |t| t.has("version") && t.has("play"));
    assert!(t.says("4K") && t.says("Festival cut"));
    t.click("version-Festival cut  ·  1080p H264 5.1");
    t.click("play");
    let source = |t: &Test| t.rt.state.watching.as_ref().and_then(|w| w.playback.as_ref()).map(|p| p.source.clone());
    t.until("the small one", |t| source(t).as_deref() == Some("movie00006-small"));
    t.player.set(|s| s.time = 1200.0);
    t.until("the time", |t| t.rt.state.watching.as_ref().unwrap().status.time == 1200.0);

    // By controller: into the menu, and up from the picture's line to the versions.
    t.pad(Pad::Down);
    t.until("the controls", |t| t.has("player-more"));
    t.click("player-more");
    t.until("the menu", |t| t.has("version-0") && t.has("version-1"));
    t.click("version-0");
    t.until("the large one", |t| source(t).as_deref() == Some("movie00006"));
    assert_eq!(t.player.last(), "paused false");
    assert!(t.player.did_last(4).contains(&"load at 1200".to_owned()), "{:?}", t.player.did_last(4));
    assert_eq!(t.server.count("POST /Sessions/Playing/Stopped"), 0, "it is still the same sitting");
}

#[test]
fn the_picture_can_be_fitted_and_the_player_says_how_it_plays() {
    let mut t = Test::home();
    t.play_next_up();
    t.press(Key::Text("z".into()));
    t.until("word of it", |t| t.says("Fill the screen"));
    assert!(t.player.last().contains("fit: Fill"), "{}", t.player.last());
    t.press(Key::Text("d".into()));
    t.until("the details", |t| t.has("details"));
    assert!(t.says("The original, as it is") && t.says("3840 × 2160"), "of the original");
    t.press(Key::Text("d".into()));
    t.pass(0.3);
    assert!(!t.has("details"));

    // Below what the file needs, the server converts it, and the panel says why.
    t.press(Key::Escape);
    t.rt.update(|ui, _| ui.configure(|c| c.quality = jellyvision_core::Quality::Low));
    t.until("the page", |t| t.has("play"));
    t.click("play");
    t.until("playback", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing));
    t.click("player-more");
    t.until("the menu", |t| t.has("player-details"));
    t.click("player-details");
    t.until("the details", |t| t.has("details"));
    assert!(t.says("Converted by the server") && t.says("above the quality chosen in Settings"));
    assert!(t.says("H264  ·  AAC  ·  8.0 Mbit/s"));
}

#[test]
fn people_change_places_without_signing_out() {
    let mut t = Test::home();
    t.click("rail-account");
    t.until("the accounts", |t| t.has("account-0"));
    assert!(!t.has("account-1"));
    t.click("account-new");
    t.until("the way in", |t| t.has("sign-in-address"));
    t.press(Key::Enter);
    t.until("who there is", |t| t.has("user-user2"));
    // She has no password, so picking her is all.
    t.click("user-user2");
    t.until("home", |t| t.has("rail-account") && t.has("play"));
    assert!(t.says("Mia"));

    // Back again with a controller alone, from the middle of a film.
    t.pad(Pad::South);
    t.until("playback", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing));
    t.pad(Pad::East);
    t.until("the page", |t| t.has("rail-account"));
    t.rt.update(|_, tx| tx.focus("rail-account", true));
    t.pad(Pad::South);
    t.until("the accounts", |t| t.has("account-1") && t.focus() == "account-0");
    t.pad(Pad::South);
    t.until("home", |t| t.rt.state.account.as_ref().is_some_and(|a| a.user_name == "demo") && t.has("play"));
    assert_eq!(t.server.count("POST /Sessions/Logout"), 0);

    // Signed out, the other one is still there to pick.
    t.rt.update(|s, _| s.engine.send(jellyvision_core::Command::SignOut));
    t.until("the accounts", |t| t.has("accounts-page"));
    assert!(t.has("account-0") && !t.has("account-1"));
    t.click("account-0");
    t.until("home", |t| t.rt.state.account.as_ref().is_some_and(|a| a.user_name == "Mia"));
}

#[test]
fn the_home_page_is_put_in_ones_own_order() {
    let mut t = Test::home();
    let rows = |t: &Test| t.rt.state.home.iter().flatten().map(jellyvision_core::HomeRow::id).collect::<Vec<_>>();
    let before = rows(&t);
    assert_eq!(before[..2], ["resume", "next"]);
    t.rt.update(|s, tx| s.arrange_home(tx));
    // With arrows alone: from the cross down to the first row, one along and pressed.
    t.until("the dialog", |t| t.has("home-list") && t.focus() == "home-close");
    t.rt.update(|_, tx| tx.focus("home-down-resume", true));
    t.press(Key::Enter);
    t.until("the first row in second place", |t| rows(t)[..2] == ["next", "resume"]);
    assert_eq!(t.focus(), "home-down-resume", "the focus goes along with the row");
    t.click("home-show-latest-library-movies");
    t.until("one row fewer", |t| rows(t).len() == before.len() - 1);
    t.press(Key::Escape);
    t.until("the page", |t| !t.has("home-list"));

    // It stays so, whatever the server sends next.
    t.press(Key::Function(5));
    t.pass(0.5);
    assert_eq!(rows(&t)[..2], ["next", "resume"]);
}

#[test]
fn a_letter_leads_to_where_it_begins() {
    let mut t = Test::home();
    t.click("rail-page-library-library-movies");
    t.until("all films", |t| t.rt.state.shelf.as_ref().is_some_and(|s| s.cards.len() == 300 && !s.syncing));
    t.pass(0.2);
    let first = |t: &Test, letter: char| {
        let shelf = t.rt.state.shelf.as_ref().unwrap();
        let at = shelf.letters.iter().find(|l| l.0 == letter).unwrap().1;
        assert!(shelf.cards[at].name.starts_with(letter), "{}", shelf.cards[at].name);
        shelf.cards[at].id.clone()
    };
    t.click("letter-P");
    let p = first(&t, 'P');
    t.until("the first with P", |t| t.rect(&p).is_some_and(|r| (0.0..60.0).contains(&r[1])));

    // The keyboard goes straight to the title.
    t.press(Key::Text("h".into()));
    let h = first(&t, 'H');
    t.until("the first with H", |t| t.rect(&h).is_some_and(|r| (0.0..60.0).contains(&r[1])));

    // A controller gets to the letters by going right.
    t.rt.update(move |_, tx| tx.focus(h, true));
    for _ in 0..12 {
        t.pad(Pad::Right);
    }
    t.pass(0.1);
    assert!(t.focus().starts_with("letter-"), "{}", t.focus());

    t.rt.update(|s, tx| tx.scroll_to_instant(s.page().key(), 0.0, 0.0));
    t.pass(0.1);
    t.click("filters");
    t.click("studio-Northlight");
    t.until("one studio's films", |t| t.rt.state.shelf.as_ref().is_some_and(|s| s.cards.len() == 60));
}

/// The photo or page that is open, and how many there are.
fn leaf(t: &Test) -> Option<(String, usize)> {
    t.rt.state.leafing.as_ref().map(|l| (l.item().id.clone(), l.at))
}

#[test]
fn photos_open_over_their_library_and_are_leafed_through() {
    let mut t = Test::home();
    t.click("rail-page-library-library-photos");
    t.until("photos", |t| t.has("photo0040") && !t.rt.state.shelf.as_ref().unwrap().syncing);
    assert!(!t.has("photoalbum0"), "albums have a page of their own");
    let order: Vec<String> = t.rt.state.shelf.as_ref().unwrap().cards.iter().map(|c| c.id.clone()).collect();
    let at = order.iter().position(|id| id == "photo0001").unwrap();
    t.show("photo0001");
    t.click("photo0001");
    assert_eq!(leaf(&t).map(|l| l.0).as_deref(), Some("photo0001"));
    t.until("the picture", |t| t.has(&format!("leaf-photo0001-{}", leaf(t).unwrap().1)));
    t.press(Key::Right);
    let next = leaf(&t).unwrap().0;
    let photos: Vec<&String> = order.iter().filter(|id| id.starts_with("photo")).collect();
    let place = photos.iter().position(|id| *id == "photo0001").unwrap();
    assert_eq!(&next, photos[place + 1], "{at}");
    t.press(Key::Left);
    t.press(Key::End);
    assert_eq!(leaf(&t).unwrap().1, photos.len() - 1);
    t.press(Key::Right);
    assert_eq!(leaf(&t).unwrap().1, photos.len() - 1, "there is nothing after the last");
    t.press(Key::Home);
    assert_eq!(leaf(&t).unwrap().1, 0);

    // Enlarged, the arrows move the picture, and only at its edge on to the next.
    t.until("the first", |t| t.has(&format!("leaf-{}-0", leaf(t).unwrap().0)));
    for _ in 0..3 {
        t.press(Key::Text("+".into()));
    }
    let wide = |t: &Test| t.rect(&format!("leaf-{}-0", leaf(t).unwrap().0)).unwrap()[2];
    assert!(wide(&t) > 1280.0, "{}", wide(&t));
    t.press(Key::Right);
    assert_eq!(leaf(&t).unwrap().1, 0);
    for _ in 0..20 {
        t.press(Key::Right);
    }
    assert!(leaf(&t).unwrap().1 > 0);

    // What the camera wrote down, and the heart.
    t.press(Key::Text("d".into()));
    t.until("the camera", |t| t.says("NIKON D750") && t.says("1/250 s"));
    let loved = leaf(&t).unwrap().0;
    t.press(Key::Text("h".into()));
    t.until("the mark", |t| {
        t.server.is_favorite(&loved) && t.rt.state.leafing.as_ref().unwrap().item().user_data.is_favorite
    });
    t.press(Key::Escape);
    assert!(leaf(&t).is_none() && *t.rt.state.page() == Page::Library("library-photos".into()));

    // Only what suits photos can be chosen among.
    assert!(!t.has("sort-Rating") && !t.has("filter-Watched"));
    t.click("part-Albums");
    t.until("the albums", |t| t.has("photoalbum0") && !t.has("photo0001"));
    t.click("photoalbum0");
    t.until("the album", |t| t.has("title:photo0000"));
    assert!(!t.has("watched") && !t.has("cast"), "nobody ticks off albums");
}

#[test]
fn a_slideshow_goes_on_by_itself_and_starts_over() {
    let mut t = Test::home();
    t.rt.update(|ui, tx| ui.open(Page::Detail("photoalbum0".into()), tx));
    t.until("the album", |t| t.has("title:photo0000") && t.has("play"));
    t.click("play");
    assert_eq!(leaf(&t).unwrap().1, 0);
    assert!(t.rt.state.leafing.as_ref().unwrap().slide.is_some());
    t.until("the next one's picture", |t| t.server.count("GET /Items/photo0001/Images") > 0);
    t.pass(1.0);
    assert!(!t.has("leaf-top"), "nothing lies over the pictures");
    t.until("the second", |t| leaf(t).unwrap().1 == 1);
    t.press(Key::End);
    let last = leaf(&t).unwrap().1;
    t.until("the first again", |t| leaf(t).unwrap().1 == 0 && last > 1);
    t.press(Key::Text(" ".into()));
    assert!(t.rt.state.leafing.as_ref().unwrap().slide.is_none());
}

#[test]
fn photos_with_a_controller_alone_and_with_a_mouse_alone() {
    let mut t = Test::home();
    while *t.rt.state.page() != Page::Library("library-photos".into()) {
        t.pad(Pad::RightShoulder);
    }
    t.until("photos", |t| t.has("photo0040") && !t.rt.state.shelf.as_ref().unwrap().syncing);
    for _ in 0..12 {
        if t.focus().starts_with("photo0") {
            break;
        }
        t.pad(if t.focus().starts_with("rail-") { Pad::Right } else { Pad::Down });
    }
    let first = t.focus();
    assert!(first.starts_with("photo0"), "{first}");
    t.pad(Pad::South);
    let start = leaf(&t).unwrap().1;
    t.pad(Pad::Right);
    t.pad(Pad::RightShoulder);
    assert_eq!(leaf(&t).unwrap().1, start + 2);
    t.pad(Pad::RightTrigger);
    assert!(t.rt.state.leafing.as_ref().unwrap().zoom > 1.0);
    t.pad(Pad::LeftTrigger);
    t.pad(Pad::North);
    assert!(t.has("leaf-about"));
    t.pad(Pad::North);
    t.pad(Pad::Start);
    assert!(t.rt.state.leafing.as_ref().unwrap().slide.is_some());
    t.pad(Pad::Start);
    t.pad(Pad::South);
    t.until("a button", |t| t.focus() == "leaf-next");
    t.pad(Pad::South);
    assert_eq!(leaf(&t).unwrap().1, start + 3);
    let here = leaf(&t).unwrap().0;
    t.pad(Pad::East);
    assert!(leaf(&t).is_none());
    t.until("the photo it ended on", |t| t.focus() == here);

    t.click(&here);
    t.until("the picture", |t| t.has(&format!("leaf-{here}-{}", start + 3)));
    t.click("leaf-next");
    assert_eq!(leaf(&t).unwrap().1, start + 4);
    // A pull to the side turns back.
    t.rt.pointer_move(400.0, 400.0);
    t.rt.pointer_down(400.0, 400.0);
    for x in 1..=10 {
        t.rt.pointer_move(400.0 + x as f32 * 40.0, 400.0);
        t.pass(0.02);
    }
    t.rt.pointer_up(800.0, 400.0);
    t.pass(0.1);
    assert_eq!(leaf(&t).unwrap().1, start + 3);
    t.rt.wheel_event(rune::WheelEvent::new(0.0, 240.0).at(640.0, 400.0));
    t.pass(0.1);
    assert!(t.rt.state.leafing.as_ref().unwrap().zoom > 1.2);
    t.press(Key::Function(1));
    assert!(t.has("help") && t.says("Slideshow") && !t.says("Next subtitles"), "only what can be done here");
    t.press(Key::Escape);
    t.click("leaf-close");
    assert!(leaf(&t).is_none());
}

#[test]
fn a_comic_is_read_page_by_page_and_goes_on_where_it_was_left() {
    let mut t = Test::home();
    t.click("rail-page-library-library-books");
    t.until("books", |t| t.has("book1") && t.says("10 titles"));
    t.click("book1");
    t.until("its page", |t| t.has("play") && t.says("Read"));
    assert!(!t.has("cast"));
    t.click("play");
    t.until("the first page", |t| t.has("leaf-book1-0"));
    t.press(Key::Right);
    t.press(Key::PageDown);
    t.until("the third page", |t| t.has("leaf-book1-2"));
    // A click on the right side of a page turns it, as does one on the left.
    for (x, page) in [(1200.0, 3), (60.0, 2)] {
        t.rt.pointer_move(x, 400.0);
        t.rt.pointer_down(x, 400.0);
        t.rt.pointer_up(x, 400.0);
        t.pass(0.6);
        assert_eq!(leaf(&t).unwrap().1, page);
    }
    t.press(Key::Text("5".into()));
    assert_eq!(leaf(&t).unwrap().1, 11);
    t.press(Key::Escape);
    t.until("the place", |t| t.server.position("book1") == 110_000);
    t.until("the way back in", |t| t.says("46 %"));
    t.click("play");
    t.until("the same page", |t| t.has("leaf-book1-11"));
    t.pad(Pad::RightShoulder);
    assert_eq!(leaf(&t).unwrap().1, 21);
    t.press(Key::End);
    t.press(Key::Right);
    assert_eq!(leaf(&t).unwrap().1, 23);
    t.press(Key::Escape);
    t.until("the tick", |t| t.server.is_played("book1") && t.server.position("book1") == 0);
}

#[test]
fn a_book_of_text_is_read_chapter_by_chapter() {
    let mut t = Test::home();
    t.rt.update(|ui, tx| ui.open(Page::Detail("book0".into()), tx));
    t.until("its page", |t| t.has("play"));
    t.click("play");
    t.until("the first chapter", |t| t.has("read-0") && t.says("The Boat") && t.says("eleven nights"));
    let at = |t: &Test| t.rt.scroll_offset_f64("read-0").map_or(0.0, |o| o.1);
    t.press(Key::Right);
    t.pass(1.0);
    let page = at(&t);
    assert!(page > 400.0, "{page}");
    t.press(Key::Down);
    t.pass(1.0);
    assert!(at(&t) > page && at(&t) < page + 200.0);
    t.until("the share read", |t| t.rt.state.reading.as_ref().unwrap().share > 0.02);

    // At its end comes the next chapter, and back leads to where that one ended.
    for _ in 0..12 {
        if t.has("read-1") {
            break;
        }
        t.press(Key::Text(" ".into()));
        t.pass(0.8);
    }
    t.until("the second chapter", |t| t.has("read-1") && t.says("Wind the clock."));
    t.press(Key::PageUp);
    t.until("the first one's end", |t| t.has("read-0") && at(t) > page);

    // With a controller, by the list of chapters.
    t.pad(Pad::North);
    t.until("the contents", |t| t.has("contents") && t.focus() == "contents-0");
    t.pad(Pad::Down);
    t.pad(Pad::Down);
    t.pad(Pad::South);
    t.until("the third chapter", |t| t.has("read-2") && !t.has("contents"));
    let before = t.rt.state.config.reading_size;
    t.pad(Pad::RightTrigger);
    assert!(t.rt.state.config.reading_size > before);
    t.pad(Pad::RightShoulder);
    t.until("the fourth", |t| t.has("read-3"));
    let share = t.rt.state.reading.as_ref().unwrap().share;
    t.pad(Pad::East);
    assert!(t.rt.state.reading.is_none());
    t.until("the place", |t| t.server.position("book0") > 5_000_000);
    assert!(share > 0.0);
    t.until("the way back in", |t| t.says("Continue  ·  6"));
    t.click("play");
    t.until("the fourth again", |t| t.has("read-3"));

    // With a mouse to the last page, and out.
    t.click("read-contents");
    t.click("contents-4");
    t.until("the last chapter", |t| t.has("read-4"));
    t.pass(0.3);
    for _ in 0..20 {
        t.rt.wheel(640.0, 400.0, -600.0);
        t.pass(0.2);
    }
    t.click("read-done");
    t.until("the tick", |t| t.server.is_played("book0"));
}

#[test]
fn a_book_that_cannot_be_read_says_why() {
    let mut t = Test::home();
    t.rt.update(|ui, tx| ui.open(Page::Detail("book3".into()), tx));
    t.until("its page", |t| t.has("play"));
    t.click("play");
    t.until("the reason", |t| t.says("MOBI files can't be read here"));
    t.server.allow_downloads(false);
    t.rt.update(|ui, tx| ui.open(Page::Detail("book0".into()), tx));
    t.until("the other's page", |t| t.has("play") && !t.says("MOBI"));
    t.click("play");
    t.until("the reason", |t| t.says("doesn't let this account have files"));
}

#[test]
fn a_recorded_book_plays_like_music() {
    let mut t = Test::home();
    t.click("rail-page-library-library-books");
    t.until("books", |t| t.has("audiobook0"));
    t.click("part-Audiobooks");
    t.until("only those", |t| t.has("audiobook0") && !t.has("book1"));
    t.click("audiobook0");
    t.until("its page", |t| t.has("play") && t.rt.state.detail.is_some());
    t.click("play");
    t.until("the bar", |t| t.has("music-bar") && t.player.last().starts_with("load"));
    assert_eq!(*t.rt.state.page(), Page::Detail("audiobook0".into()));
}

#[test]
fn the_dashboard_is_for_those_who_run_the_server() {
    let mut t = Test::office("Users");
    t.until("the users", |t| t.has("user-user2"));
    t.server.set_administrator(false);
    t.rt.state.engine.send(Command::Refresh);
    t.until("home", |t| *t.rt.state.page() == Page::Home && !t.has("rail-page-office"));
}

#[test]
fn a_user_is_added_and_changed_with_the_keyboard_alone() {
    let mut t = Test::home();
    t.until("the way there", |t| t.has("rail-page-office"));
    t.tab_to("rail-page-office");
    t.until("the dashboard", |t| t.says("Jellyfin 10.11"));
    t.tab_to("office-Users");
    t.until("the users", |t| t.has("user-user2"));
    t.tab_to("user-add");
    t.until("the question", |t| t.focus() == "asked");
    // Names are for one user each.
    t.type_text("mia");
    t.press(Key::Enter);
    t.until("why not", |t| t.says("has this name already"));
    for _ in 0..3 {
        t.press(Key::Backspace);
    }
    t.type_text("Noor");
    t.press(Key::Enter);
    t.until("the next question", |t| t.says("Password for Noor") && t.focus() == "asked");
    t.type_text("abc");
    assert!(!t.says("abc"), "nobody else should read it");
    t.press(Key::Enter);
    t.until("the new user", |t| t.server.look("Users").as_array().unwrap().iter().any(|u| u["Name"] == "Noor"));

    t.until("no dialog", |t| !t.rt.state.has_dialog());
    t.tab_to("user-user2");
    t.until("Mia's page", |t| t.has("field-/IsDisabled"));
    t.tab_to("field-/IsDisabled");
    t.tab_to("field-/MaxActiveSessions");
    t.until("the question", |t| t.focus() == "asked");
    t.type_text("x");
    t.press(Key::Enter);
    t.until("why not", |t| t.says("isn't a number"));
    t.press(Key::Backspace);
    t.press(Key::Backspace);
    t.type_text("3");
    t.press(Key::Enter);
    let policy = |t: &Test| t.server.look("Users")[1]["Policy"].clone();
    assert_eq!(policy(&t)["IsDisabled"], false, "only once it is saved");
    t.tab_to("save");
    t.until("it on the server", |t| policy(t)["IsDisabled"] == true && policy(t)["MaxActiveSessions"] == 3);
    assert_eq!(policy(&t)["SomethingNewer"], 7, "what isn't known here stays");
    t.until("no more to save", |t| !t.has("save"));
}

#[test]
fn nobody_locks_themselves_out() {
    let mut t = Test::office("Users");
    t.until("the users", |t| t.has("user-user1"));
    t.click("user-user1");
    t.until("one's own page", |t| t.has("field-/EnableMediaPlayback"));
    assert!(!t.has("field-/IsAdministrator") && !t.has("field-/IsDisabled") && !t.has("user-remove"));
}

#[test]
fn a_library_is_made_with_a_controller_alone() {
    let mut t = Test::home();
    t.until("the way there", |t| t.has("rail-page-office"));
    t.pad(Pad::Left);
    t.steer_to("rail-page-office");
    t.until("the dashboard", |t| t.says("Jellyfin 10.11"));
    t.steer_to("office-Libraries");
    t.steer_to("library-add");
    t.until("the dialog", |t| t.focus() == "library-name");
    t.pad(Pad::South);
    t.until("the question", |t| t.has("asking"));
    t.until("the question", |t| t.focus() == "asked");
    t.pad(Pad::South);
    t.until("the keyboard", |t| t.focus().starts_with("type-"));
    t.type_on_screen("type-1-4");
    t.type_on_screen("type-1-7");
    t.pad(Pad::Start);
    t.until("the name", |t| !t.has("asking") && t.focus() == "library-folder");
    t.pad(Pad::South);
    t.until("the drives", |t| t.has("folder-0") && t.focus() == "folder-0");
    t.pad(Pad::South);
    t.until("the drive", |t| t.has("folder-2") && t.focus() == "folder-use");
    t.steer_to("folder-2");
    t.until("the folder", |t| t.focus() == "folder-use" && t.has("folder-5"));
    t.pad(Pad::South);
    t.until("the way on", |t| !t.has("picking") && t.has("library-create"));
    t.steer_to("library-create");
    let made = |t: &Test| {
        let all = t.server.look("Library/VirtualFolders");
        all.as_array().unwrap().iter().find(|l| l["CollectionType"] == "movies" && l["Name"] != "Films").cloned()
    };
    t.until("the library", |t| made(t).is_some());
    assert_eq!(made(&t).unwrap()["Locations"].as_array().unwrap().len(), 1);
}

#[test]
fn with_a_mouse_things_are_asked_for_twice_before_they_go() {
    let mut t = Test::office("Devices");
    t.until("the devices", |t| t.has("device-remove-0"));
    let devices = |t: &Test| t.server.look("Devices")["Items"].as_array().unwrap().len();
    let before = devices(&t);
    t.click("device-remove-0");
    t.until("the question", |t| t.has("sure-yes"));
    t.click("sure-no");
    t.until("no question", |t| !t.has("sure"));
    assert_eq!(devices(&t), before);
    t.click("device-remove-0");
    t.until("the question", |t| t.has("sure-yes"));
    t.click("sure-yes");
    t.until("one less", |t| devices(t) == before - 1);

    t.click("office-Tasks");
    t.until("the tasks", |t| t.has("task-optimise"));
    t.click("task-optimise");
    t.until("its page", |t| t.has("time-new"));
    t.click("time-new");
    t.click("time-kind-Every week");
    t.click("time-day-Sunday");
    t.click("time-later");
    t.click("time-add");
    t.until("when", |t| t.says("Every Sunday at 03:30"));
    t.click("time-remove-0");
    t.until("no more", |t| !t.has("time-0"));
    t.click("task-run");
    t.until("it at work", |t| t.says("Running"));
}

#[test]
fn a_plugins_settings_are_asked_for_by_what_they_are() {
    let mut t = Test::office("Plugins");
    t.until("the plugins", |t| t.has("plugin-plugin-tmdb"));
    t.click("plugin-plugin-tmdb");
    t.until("its settings", |t| t.has("field-/TmdbApiKey"));
    assert!(t.says("One more setting can only be changed"));
    t.click("field-/IncludeAdult");
    t.click("field-/TmdbApiKey");
    t.until("the question", |t| t.focus() == "asked");
    t.type_text("made-up");
    t.click("asked-done");
    // Going away doesn't lose what wasn't saved.
    t.press(Key::Escape);
    t.until("the plugins", |t| t.has("office-Plugins"));
    t.click("plugin-plugin-tmdb");
    t.until("still to be saved", |t| t.has("save"));
    assert!(!t.says("made-up"));
    let before = t.server.look("Plugins/plugin-tmdb/Configuration");
    t.click("save");
    let now = |t: &Test| t.server.look("Plugins/plugin-tmdb/Configuration");
    t.until("it saved", |t| now(t)["TmdbApiKey"] == "made-up" && now(t)["IncludeAdult"] == true);
    assert_eq!(now(&t)["Nested"], before["Nested"]);
}

#[test]
fn every_page_of_the_dashboard_can_be_shown() {
    let mut t = Test::home();
    t.until("the way there", |t| t.has("rail-page-office"));
    t.click("rail-page-office");
    t.until("the dashboard", |t| t.says("Jellyfin 10.11"));
    let sections = [
        ("Users", "user-user1"),
        ("Libraries", "library-add"),
        ("Tasks", "task-scan"),
        ("Plugins", "packages"),
        ("Devices", "device-0"),
        ("Keys", "key-add"),
        ("Server", "area-network"),
        ("Activity", "activity-1"),
        ("Logs", "log-log_20261225.log"),
    ];
    for (section, shows) in sections {
        t.click(&format!("office-{section}"));
        t.until(section, |t| t.has(shows));
    }
    let log = "log_20261225.log".to_owned();
    let of = [
        (Thing::Log(log), "piece-0"),
        (Thing::Packages, "source-0"),
        (Thing::Area(String::new()), "field-/ServerName"),
        (Thing::Area("encoding".into()), "field-/HardwareAccelerationType"),
        (Thing::Area("network".into()), "field-/EnableRemoteAccess"),
        (Thing::Area("branding".into()), "field-/LoginDisclaimer"),
        (Thing::Area("livetv".into()), "tuner-0"),
    ];
    for (thing, shows) in of {
        t.rt.update(|ui, tx| ui.open(Page::Of(thing.clone()), tx));
        t.until(shows, |t| t.has(shows));
    }
}

/// What is on screen without having asked for its translation, though it has one.
fn unasked(t: &Test, known: &std::collections::BTreeMap<String, bool>, out: &mut std::collections::BTreeSet<String>) {
    for e in t.rt.elements().iter().filter(|e| !e.exiting) {
        for said in [&e.text, &e.label].into_iter().flatten() {
            for part in said.split("  ·  ").filter(|p| p.chars().any(char::is_alphabetic) && !p.contains('‹')) {
                // Values from the server have the same words here and there.
                if known.contains_key(part) || std::env::var_os("UNASKED").is_some() {
                    out.insert(format!("{part}  ({})", t.rt.state.page().key()));
                }
            }
        }
    }
}

#[test]
fn every_text_asks_for_its_translation() {
    let known = crate::lang::texts::texts();
    let mut t = Test::home();
    t.until("the way there", |t| t.has("rail-page-office"));
    crate::lang::speak_marked(known.keys().cloned());
    let mut found = std::collections::BTreeSet::new();
    let of = |thing: Thing| Page::Of(thing);
    let pages = [
        Page::Home,
        Page::Search,
        Page::Settings,
        Page::Live,
        Page::Library("library-movies".into()),
        Page::Library("library-music".into()),
        Page::Library("library-photos".into()),
        Page::Library("library-books".into()),
        Page::Detail("movie00006".into()),
        Page::Detail("series001".into()),
        Page::Detail("series001s1e2".into()),
        Page::Detail("book0".into()),
        Page::Office,
        of(Thing::User("user2".into())),
        of(Thing::Task("scan".into())),
        of(Thing::Plugin("plugin-tmdb".into())),
        of(Thing::Packages),
        of(Thing::Area(String::new())),
        of(Thing::Area("encoding".into())),
        of(Thing::Area("network".into())),
        of(Thing::Area("branding".into())),
        of(Thing::Area("livetv".into())),
    ];
    for page in pages {
        t.rt.update(|ui, tx| ui.open(page.clone(), tx));
        t.pass(0.2);
        // Once what the server says is there.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(150) {
            t.rt.frame(1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(3));
        }
        unasked(&t, &known, &mut found);
        if page == Page::Office {
            for section in ["Users", "Libraries", "Tasks", "Plugins", "Devices", "Keys", "Server", "Activity", "Logs"] {
                t.click(&format!("office-{section}"));
                t.pass(0.2);
                std::thread::sleep(Duration::from_millis(60));
                t.pass(0.2);
                unasked(&t, &known, &mut found);
            }
        }
    }
    t.press(Key::Function(1));
    t.pass(0.3);
    unasked(&t, &known, &mut found);
    t.press(Key::Escape);
    // Questions, menus and the player.
    t.rt.update(|ui, tx| ui.open(Page::Office, tx));
    for (section, button, close) in [
        ("Libraries", "library-add", "founding-close"),
        ("Users", "user-add", "asking-close"),
        ("Devices", "device-remove-0", "sure-close"),
    ] {
        t.click(&format!("office-{section}"));
        t.until(button, |t| t.has(button));
        t.click(button);
        t.pass(0.3);
        unasked(&t, &known, &mut found);
        t.click(close);
        t.pass(0.3);
    }
    t.rt.update(|ui, tx| ui.open(Page::Detail("movie00006".into()), tx));
    t.until("its page", |t| t.has("play"));
    for button in ["playlist", "device"] {
        if t.has(button) {
            t.click(button);
            t.pass(0.3);
            unasked(&t, &known, &mut found);
            t.press(Key::Escape);
        }
    }
    t.click("play");
    t.until("playback", |t| t.rt.state.watching.as_ref().is_some_and(|w| w.status.phase == Phase::Playing));
    for key in ["i", "q", "a", "s"] {
        t.press(Key::Text(key.into()));
        t.pass(0.3);
        unasked(&t, &known, &mut found);
    }
    // The server names its libraries, and what is in them, in the same words.
    let named =
        ["Films", "Series", "Music", "Photos", "Books", "Playlists", "Live TV", "General", "Library", "Subtitles"];
    let tracks = ["English", "German"];
    found.retain(|f| !named.iter().chain(&tracks).any(|n| f.starts_with(&format!("{n}  ("))));
    assert!(found.is_empty(), "these are shown in English only: {found:#?}");
}
