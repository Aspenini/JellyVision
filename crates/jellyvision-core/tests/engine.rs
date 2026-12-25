//! The whole engine against a made-up server: signing in, browsing, losing the connection.

use jellyvision_core::*;
use jellyvision_testserver::Server;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
    fn read(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap().get(account).cloned()
    }
    fn write(&self, account: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(account.into(), secret.into());
        Ok(())
    }
    fn delete(&self, account: &str) {
        self.0.lock().unwrap().remove(account);
    }
}

struct App {
    engine: Engine,
    secrets: Arc<Secrets>,
}

impl App {
    fn start(dir: &Path, secrets: Arc<Secrets>) -> Self {
        let dirs = Dirs { config: dir.join("config"), cache: dir.join("cache") };
        let config = Config::load(&dirs.config);
        let engine = Engine::start(config, dirs, secrets.clone(), "PC".into(), || {}).unwrap();
        Self { engine, secrets }
    }

    /// The first event `f` accepts; others are skipped.
    fn wait<T>(&self, what: &str, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            while let Some(event) = self.engine.try_event() {
                if let Some(found) = f(&event) {
                    return found;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn sign_in(&self, server: &Server) {
        self.engine.send(Command::Connect(server.address().into()));
        self.wait("the server", |e| matches!(e, Event::ServerFound { .. }).then_some(()));
        self.engine.send(Command::SignIn { name: "demo".into(), password: Password("demo".into()) });
        self.wait("sign-in", |e| matches!(e, Event::SignedIn(_)).then_some(()));
    }

    fn whole_library(&self, id: &str, size: usize) -> Arc<[Card]> {
        self.engine.send(Command::Library { id: id.into(), sort: Sort::Name, filter: Filter::All });
        self.wait("the library", |e| match e {
            Event::Library { cards, syncing: false, .. } if cards.len() == size => Some(cards.clone()),
            _ => None,
        })
    }
}

fn fresh(movies: usize) -> (Server, tempfile::TempDir, App) {
    let server = Server::start(0, movies).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = App::start(dir.path(), Arc::default());
    app.wait("the sign-in page", |e| matches!(e, Event::SignedOut { expired: false }).then_some(()));
    (server, dir, app)
}

#[test]
fn everything_seen_once_is_there_at_the_next_start_without_the_server() {
    let (server, dir, app) = fresh(700);
    app.sign_in(&server);
    app.engine.send(Command::Home);
    let rows = app.wait("home", |e| match e {
        Event::Home(rows) if rows.iter().any(|r| r.library_name == "Series") => Some(rows.clone()),
        _ => None,
    });
    assert_eq!(rows[0].kind, HomeRowKind::Resume);
    let cards = app.whole_library("library-movies", 700);
    app.engine.send(Command::Detail("series003".into()));
    app.wait("the series", |e| {
        matches!(e, Event::Detail(d) if d.episodes.len() == 16 && d.seasons.len() == 2).then_some(())
    });
    let config = std::fs::read_to_string(dir.path().join("config/settings.json")).unwrap();
    assert!(!config.contains(jellyvision_testserver::TOKEN), "the token stays out of the settings file");
    let secrets = app.secrets.clone();
    drop(app);

    server.set_online(false);
    let app = App::start(dir.path(), secrets);
    app.wait("the saved account", |e| matches!(e, Event::SignedIn(a) if a.user_name == "demo").then_some(()));
    app.engine.send(Command::Home);
    let start = Instant::now();
    let cached = app.wait("cached home", |e| if let Event::Home(rows) = e { Some(rows.clone()) } else { None });
    assert_eq!(cached, rows);
    app.engine.send(Command::Library { id: "library-movies".into(), sort: Sort::Name, filter: Filter::All });
    let offline =
        app.wait("cached library", |e| if let Event::Library { cards, .. } = e { Some(cards.clone()) } else { None });
    assert_eq!(offline, cards);
    app.engine.send(Command::Detail("series003".into()));
    app.wait("cached series", |e| matches!(e, Event::Detail(d) if d.episodes.len() == 16).then_some(()));
    app.engine.send(Command::Search("silent harb".into()));
    app.wait("search", |e| {
        matches!(e, Event::SearchResults { items, .. } if items[0].name == "Silent Harbour").then_some(())
    });
    assert!(start.elapsed() < Duration::from_secs(1), "cached pages waited for the network: {:?}", start.elapsed());
}

#[test]
fn a_favourite_set_offline_reaches_the_server_later_and_then_stays() {
    let (server, _dir, app) = fresh(20);
    app.sign_in(&server);
    app.whole_library("library-movies", 20);
    server.set_online(false);
    app.engine.send(Command::SetFavorite("movie00004".into(), true));
    app.wait("the mark", |e| {
        matches!(e, Event::UserData { id, data } if id == "movie00004" && data.is_favorite).then_some(())
    });
    app.wait("offline", |e| matches!(e, Event::Network(Network::Offline)).then_some(()));
    assert!(!server.is_favorite("movie00004"));
    server.set_online(true);
    app.engine.send(Command::Refresh);
    app.wait("online", |e| matches!(e, Event::Network(Network::Online)).then_some(()));
    let start = Instant::now();
    while !server.is_favorite("movie00004") {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_second_sync_asks_only_for_changes_and_notices_deletions() {
    let (server, _dir, app) = fresh(650);
    app.sign_in(&server);
    app.whole_library("library-movies", 650);
    let before = server.count("GET /Items");
    server.remove("movie00100");
    app.engine.send(Command::Refresh);
    app.whole_library("library-movies", 649);
    // Two deltas and a count for each of two libraries, and one list of ids.
    std::thread::sleep(Duration::from_millis(300));
    assert!(server.count("GET /Items") - before <= 7, "{}", server.count("GET /Items") - before);
}

#[test]
fn playing_goes_through_the_relay_and_the_place_is_kept() {
    let (server, _dir, app) = fresh(20);
    app.sign_in(&server);
    let play = |item: &str, transcode| {
        app.engine.send(Command::Play { item: item.into(), quality: Quality::Original, from_start: false, transcode });
        app.wait("playback", |e| match e {
            Event::Playable(p) => Some(p.clone()),
            Event::PlayFailed(why) => panic!("{why}"),
            _ => None,
        })
    };
    let p = play("series003s1e8", false);
    assert!(p.url.starts_with("http://127.0.0.1:") && !p.url.contains(jellyvision_testserver::TOKEN));
    assert!(!p.url.starts_with(server.address()));
    assert_eq!(p.next.as_ref().map(|n| n.id.as_str()), Some("series003s2e1"), "the next season follows");
    assert_eq!(p.segments.len(), 1);
    app.engine.send(Command::Report(Tick {
        playback: p,
        kind: TickKind::Stop,
        time: 600.0,
        paused: false,
        muted: false,
    }));
    app.wait("the new place", |e| {
        matches!(e, Event::UserData { data, .. } if data.playback_position_ticks == 6_000_000_000).then_some(())
    });
    assert_eq!(server.posted("/Sessions/Playing/Stopped")[0]["PlayMethod"], "DirectPlay");
    assert_eq!(play("series003s1e8", false).start, 600.0);
    let p = play("series003s1e8", true);
    assert!(p.url.contains("master.m3u8"));

    // Closing the app while something plays: progress, stop, gone.
    let tick = |kind, time| Command::Report(Tick { playback: p.clone(), kind, time, paused: false, muted: false });
    app.engine.send(tick(TickKind::Progress, 700.0));
    app.engine.send(tick(TickKind::Stop, 720.0));
    let start = Instant::now();
    assert!(app.engine.flush().recv().is_err(), "it only ever hangs up");
    drop(app);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(server.posted("/Sessions/Playing/Stopped")[1]["PositionTicks"], 7_200_000_000_i64);
}

#[test]
fn a_revoked_token_leads_back_to_signing_in() {
    let (server, dir, app) = fresh(5);
    app.sign_in(&server);
    server.revoke();
    app.engine.send(Command::Home);
    app.wait("sign-out", |e| matches!(e, Event::SignedOut { expired: true }).then_some(()));
    assert!(app.secrets.0.lock().unwrap().is_empty());
    assert_eq!(Config::load(&dir.path().join("config")).account, None);
}

#[test]
fn quick_connect_signs_in_and_wrong_passwords_and_addresses_say_so() {
    let (server, _dir, app) = fresh(5);
    let failure = || app.wait("a failure", |e| if let Event::SignInFailed(e) = e { Some(e.clone()) } else { None });
    app.engine.send(Command::Connect("ftp://x".into()));
    assert_eq!(failure(), SignInError::BadAddress);
    app.engine.send(Command::Connect("127.0.0.1:1".into()));
    assert_eq!(failure(), SignInError::Unreachable);
    app.engine.send(Command::Connect(server.address().into()));
    let code = app.wait("the code", |e| {
        if let Event::ServerFound { quick_connect, .. } = e { quick_connect.clone() } else { None }
    });
    assert_eq!(code, "482913");
    app.engine.send(Command::SignIn { name: "demo".into(), password: Password("wrong".into()) });
    assert_eq!(failure(), SignInError::WrongPassword);
    app.wait("approval", |e| matches!(e, Event::SignedIn(_)).then_some(()));
}

#[test]
fn artwork_arrives_and_is_kept() {
    let (server, _dir, app) = fresh(5);
    app.sign_in(&server);
    let image = ImageRef { item: "movie00001".into(), kind: ImageKind::Primary, tag: "t1".into(), width: 64 };
    for _ in 0..2 {
        app.engine.send(Command::Art { image: image.clone(), ahead: false });
        app.wait("artwork", |e| {
            matches!(e, Event::Art { image: i, bytes: Some(b) } if *i == image && b.len() > 100).then_some(())
        });
    }
    assert_eq!(server.count("GET /Items/movie00001/Images"), 1);
}
