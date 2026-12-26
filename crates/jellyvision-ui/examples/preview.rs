//! The whole app against a made-up server, for looking at pages without a window:
//! `cargo run -p jellyvision-ui --example preview -- --realtime --snap out.png --at 3 --script steps.json`
//! `JV_THEME`, `JV_SCALE`, `JV_OFFLINE` and `JV_SIGNED_OUT` set the scene. `JV_PAD` is what a controller
//! does and at which second, as in `1.5 North, 2 Down`.

use jellyvision_core::{Account, Config, Dirs, Engine, SecretStore, ThemeName};
use jellyvision_testserver::{Server, TOKEN};
use jellyvision_ui::{Pad, Ui, Video, app};
use std::sync::Arc;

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

fn pad(name: &str) -> Pad {
    match name {
        "Up" => Pad::Up,
        "Down" => Pad::Down,
        "Left" => Pad::Left,
        "Right" => Pad::Right,
        "South" => Pad::South,
        "West" => Pad::West,
        "North" => Pad::North,
        "LeftTrigger" => Pad::LeftTrigger,
        "RightTrigger" => Pad::RightTrigger,
        "RightStick" => Pad::RightStick,
        _ => panic!("no part of a controller is called {name} here"),
    }
}

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let server = Server::start(0, 700).expect("a free port");
    let dir = tempfile::tempdir().expect("a temporary folder");
    let dirs = Dirs { config: dir.path().join("config"), cache: dir.path().join("cache") };
    let account = Account {
        server: server.address().into(),
        server_id: "testserver".into(),
        server_name: "Living Room".into(),
        user_id: "user1".into(),
        user_name: "demo".into(),
    };
    let config = Config {
        account: set("JV_SIGNED_OUT").is_none().then_some(account),
        theme: match set("JV_THEME").as_deref() {
            Some("oled") => ThemeName::Oled,
            Some("ember") => ThemeName::Ember,
            Some("daylight") => ThemeName::Daylight,
            _ => ThemeName::Midnight,
        },
        scale: set("JV_SCALE").and_then(|s| s.parse().ok()).unwrap_or(1.0),
        ..Config::load(&dirs.config)
    };
    if set("JV_OFFLINE").is_some() {
        server.set_online(false);
    }
    let app = app(move |waker| {
        let wake = waker.clone();
        let engine = Engine::start(config.clone(), dirs, Arc::new(Known), "Preview".into(), move || wake());
        let options = jellyvision_player::Options { silent: true };
        let video = Video::new(waker.clone(), config.volume, options);
        Ui::new(engine.expect("threads start"), config, video, waker)
    });
    let handle = app.handle();
    let presses = set("JV_PAD").unwrap_or_default();
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        for press in presses.split(',').filter_map(|p| p.trim().split_once(' ')) {
            let at = std::time::Duration::from_secs_f64(press.0.parse().expect("a number of seconds"));
            std::thread::sleep(at.saturating_sub(start.elapsed()));
            let pad = pad(press.1);
            handle.update(move |ui, tx| ui.on_pad(pad, false, tx));
        }
    });
    app.run();
    drop((server, dir));
}
