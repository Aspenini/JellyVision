//! The desktop program: folders, the credential store and game controllers, around `jellyvision-ui`.

#![forbid(unsafe_code)]
// Without this, Windows opens a console beside the window. Debug builds keep it for messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod controller;

use jellyvision_core::{Config, Dirs, Engine, SecretStore};
use jellyvision_player::Options;
use jellyvision_ui::{Ui, Video, app};
use rune::credentials::Credentials;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

const APP_ID: &str = "org.jellyvision.JellyVision";

/// Windows Credential Manager, the macOS keychain or the Secret Service.
struct SystemSecrets(Credentials);

impl SecretStore for SystemSecrets {
    fn read(&self, account: &str) -> Option<String> {
        let found = self.0.read_account(APP_ID, account).ok()??;
        String::from_utf8(found.secret().to_vec()).ok()
    }

    fn write(&self, account: &str, secret: &str) -> Result<(), String> {
        self.0.write_account(APP_ID, account, secret.as_bytes()).map_err(|e| e.to_string())
    }

    fn delete(&self, account: &str) {
        let _ = self.0.delete_account(APP_ID, account);
    }
}

/// `JELLYVISION_DATA` keeps everything but the sign-in token in one folder of your choice.
fn dirs() -> Option<Dirs> {
    if let Some(root) = std::env::var_os("JELLYVISION_DATA").filter(|r| !r.is_empty()) {
        let root = PathBuf::from(root);
        return Some(Dirs { config: root.join("config"), cache: root.join("cache") });
    }
    let own = rune::dirs::AppDirs::new(APP_ID)?;
    Some(Dirs { config: own.config().into(), cache: own.cache().into() })
}

/// What the server's list of devices calls this one.
fn device_name() -> String {
    let named = ["COMPUTERNAME", "HOSTNAME"].into_iter().find_map(|v| std::env::var(v).ok());
    named
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Desktop".into())
}

fn main() -> ExitCode {
    let Some(dirs) = dirs() else {
        eprintln!("JellyVision found no home folder to keep its settings in. Set JELLYVISION_DATA to a folder.");
        return ExitCode::FAILURE;
    };
    let config = Config::load(&dirs.config);
    let app = app(move |waker| {
        let (wake, secrets) = (waker.clone(), Arc::new(SystemSecrets(Credentials::system())));
        let engine = Engine::start(config.clone(), dirs, secrets, device_name(), move || wake());
        let video = Video::new(waker.clone(), config.volume, Options::default());
        Ui::new(engine.expect("the system can start threads"), config, video, waker)
    });
    controller::listen(app.handle());
    app.run();
    ExitCode::SUCCESS
}
