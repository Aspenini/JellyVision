//! The whole app against a made-up server, for looking at pages without a window:
//! `cargo run -p jellyvision-ui --example preview -- --realtime --snap out.png --at 3 --script steps.json`
//! `JV_THEME`, `JV_SCALE`, `JV_OFFLINE` and `JV_SIGNED_OUT` set the scene.

use jellyvision_core::{Account, Config, Dirs, Engine, SecretStore, ThemeName};
use jellyvision_testserver::{Server, TOKEN};
use jellyvision_ui::{Ui, Video, app};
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
    app(move |waker| {
        let wake = waker.clone();
        let engine = Engine::start(config.clone(), dirs, Arc::new(Known), "Preview".into(), move || wake());
        let options = jellyvision_player::Options { silent: true };
        let video = Video::new(waker.clone(), config.volume, options);
        Ui::new(engine.expect("threads start"), config, video, waker)
    })
    .run();
    drop((server, dir));
}
