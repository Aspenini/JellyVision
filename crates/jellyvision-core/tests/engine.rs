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

    fn playable(&self) -> Arc<Playback> {
        self.wait("playback", |e| match e {
            Event::Playable(p) => Some(p.clone()),
            Event::PlayFailed(why) => panic!("{why:?}"),
            _ => None,
        })
    }

    /// Waits until the server has had its say too.
    fn search(&self, text: &str) -> Vec<Item> {
        self.engine.send(Command::Search(text.into()));
        self.wait("search results", |e| match e {
            Event::SearchResults { query, items, searching: false } if query == text => Some(items.clone()),
            _ => None,
        })
    }

    fn titles(&self, id: &str) -> Vec<String> {
        self.engine.send(Command::Detail(id.into()));
        self.wait("the titles", |e| match e {
            Event::Detail(d) if d.item.id == id => Some(d.titles.as_ref()?.iter().map(|i| i.id.clone()).collect()),
            _ => None,
        })
    }

    fn whole_library(&self, id: &str, size: usize) -> Arc<[Card]> {
        self.engine.send(Command::Library { id: id.into(), view: View::default() });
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
    app.wait("the sign-in page", |e| matches!(e, Event::SignedOut { expired: false, .. }).then_some(()));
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
    app.engine.send(Command::Library { id: "library-movies".into(), view: View::default() });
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
fn a_playlist_is_made_changed_in_order_and_remembered() {
    let (server, _dir, app) = fresh(20);
    app.sign_in(&server);
    let items = vec!["movie00002".to_owned(), "movie00004".into()];
    app.engine.send(Command::AddToPlaylist { playlist: AddTo::New("For later".into()), items });
    app.wait("the new playlist", |e| matches!(e, Event::AddedTo(name) if name == "For later").then_some(()));
    app.engine.send(Command::Playlists);
    let known = app.wait("the playlists", |e| if let Event::Playlists(all) = e { Some(all.clone()) } else { None });
    let made = known.iter().find(|p| p.name == "For later").unwrap();
    let playlist = AddTo::Known { id: made.id.clone(), name: made.name.clone() };
    app.engine.send(Command::AddToPlaylist { playlist, items: vec!["movie00002".into(), "movie00009".into()] });
    app.wait("the addition", |e| matches!(e, Event::AddedTo(_)).then_some(()));
    assert_eq!(server.playlist("For later"), ["movie00002", "movie00004", "movie00002", "movie00009"]);

    app.engine.send(Command::Detail(made.id.clone()));
    let entries: Vec<_> = app.wait("the places", |e| match e {
        Event::Detail(d) => d.titles.as_ref()?.iter().map(|i| i.playlist_item_id.clone()).collect(),
        _ => None,
    });
    assert_eq!(entries.iter().collect::<std::collections::HashSet<_>>().len(), 4, "one film, two places");
    let edit = |edit| app.engine.send(Command::EditPlaylist { id: made.id.clone(), edit });
    edit(PlaylistEdit::Move { entry: entries[3].clone(), to: 0 });
    edit(PlaylistEdit::Remove(entries[0].clone()));
    let left = app.wait("the outcome", |e| match e {
        Event::PlaylistItems { items, .. } if items.len() == 3 => {
            Some(items.iter().map(|i| i.id.clone()).collect::<Vec<_>>())
        }
        _ => None,
    });
    assert_eq!(left, ["movie00009", "movie00004", "movie00002"]);
    assert_eq!(server.playlist("For later"), left);
    server.set_online(false);
    assert_eq!(app.titles(&made.id), left, "still there without the server");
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
    // Two deltas and a count for each of seven libraries, and one list of ids.
    std::thread::sleep(Duration::from_millis(300));
    assert!(server.count("GET /Items") - before <= 22, "{}", server.count("GET /Items") - before);
}

#[test]
fn playing_goes_through_the_relay_and_the_place_is_kept() {
    let (server, _dir, app) = fresh(20);
    app.sign_in(&server);
    let play = |item: &str, transcode| {
        app.engine.send(Command::Play {
            item: item.into(),
            quality: Quality::Original,
            from_start: false,
            transcode,
            want: Want::default(),
        });
        app.playable()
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
        volume: 80.0,
        audio: Some(1),
        subtitle: None,
        repeat: api::Repeating::None,
        shuffled: false,
    }));
    app.wait("the new place", |e| {
        matches!(e, Event::UserData { data, .. } if data.playback_position_ticks == 6_000_000_000).then_some(())
    });
    // The place is kept here first; the server hears of it a moment later.
    let start = Instant::now();
    while server.posted("/Sessions/Playing/Stopped").is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(server.posted("/Sessions/Playing/Stopped")[0]["PlayMethod"], "DirectPlay");
    assert_eq!(play("series003s1e8", false).start, 600.0);
    let p = play("series003s1e8", true);
    assert!(p.url.contains("master.m3u8"));

    // Closing the app while something plays: progress, stop, gone.
    let tick = |kind, time| {
        Command::Report(Tick {
            playback: p.clone(),
            kind,
            time,
            paused: false,
            muted: false,
            volume: 80.0,
            audio: Some(1),
            subtitle: None,
            repeat: api::Repeating::None,
            shuffled: false,
        })
    };
    app.engine.send(tick(TickKind::Progress, 700.0));
    app.engine.send(tick(TickKind::Stop, 720.0));
    let start = Instant::now();
    assert!(app.engine.flush().recv().is_err(), "it only ever hangs up");
    drop(app);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(server.posted("/Sessions/Playing/Stopped")[1]["PositionTicks"], 7_200_000_000_i64);
}

#[test]
fn a_collection_lists_its_titles_in_order_also_without_the_server() {
    let (server, _dir, app) = fresh(40);
    app.sign_in(&server);
    let expected = ["movie00031", "movie00004", "movie00012", "series002"];
    assert_eq!(app.titles("collection0"), expected);
    assert!(app.titles("collection2").is_empty(), "an empty one is known to be empty");
    server.set_online(false);
    assert_eq!(app.titles("collection0"), expected);
}

#[test]
fn search_also_finds_what_was_never_opened_here() {
    let (server, _dir, app) = fresh(40);
    app.sign_in(&server);
    app.whole_library("library-movies", 40);
    // No series' page was opened, so the only episodes stored are the ones on the home page.
    let episodes = app.search("silent");
    assert!(episodes.iter().filter(|i| i.kind == ItemKind::Episode).count() > 8);
    let films = episodes.iter().filter(|i| i.kind == ItemKind::Movie).map(|i| &i.id);
    let once: std::collections::HashSet<_> = films.clone().collect();
    assert!(films.count() == once.len() && !once.is_empty(), "nothing is listed twice");

    let people = app.search("okafor");
    assert_eq!(people.iter().map(|i| (i.kind, &*i.name)).collect::<Vec<_>>(), [(ItemKind::Person, "Tobias Okafor")]);
    assert_eq!(app.titles(&people[0].id).len(), 40 + 36, "every film and series lists them");
    assert_eq!(app.search("lighthouse coll")[0].kind, ItemKind::BoxSet);

    // Typing on doesn't ask the server for every letter.
    let before = server.count("GET /Persons");
    for text in ["g", "go", "gol", "gold"] {
        app.engine.send(Command::Search(text.into()));
    }
    app.search("golden");
    assert_eq!(server.count("GET /Persons") - before, 1);

    server.set_online(false);
    assert!(app.search("silent").iter().any(|i| i.kind == ItemKind::Movie), "what is stored still turns up");
}

#[test]
fn a_converted_video_brings_the_sound_and_subtitles_asked_for() {
    let (server, _dir, app) = fresh(5);
    app.sign_in(&server);
    let play = |quality, transcode, want| {
        let item = "movie00001".into();
        app.engine.send(Command::Play { item, quality, from_start: true, transcode, want });
        app.playable()
    };
    let list = |l: &str| vec![l.to_owned()];
    let chosen = |offers: &[Offer]| offers.iter().find(|o| o.selected).map(|o| o.stream);
    let shown = |p: &Playback| p.subtitles.iter().find(|s| s.selected).map(|s| s.stream);

    // The original has everything inside, for the player to choose from.
    let p = play(Quality::Original, false, Want::default());
    assert_eq!((p.method, p.audio.len(), p.drawn.len(), p.subtitles.len()), (api::PlayMethod::DirectPlay, 0, 0, 0));

    // A file beside it is another matter: the player has to be told, and which one to show.
    let beside = |want| {
        let item = "movie00003".into();
        app.engine.send(Command::Play { item, quality: Quality::Original, from_start: true, transcode: false, want });
        app.playable()
    };
    let p = beside(Want { show_subtitles: true, ..Want::default() });
    assert_eq!((p.method, p.subtitles.len(), shown(&p)), (api::PlayMethod::DirectPlay, 1, Some(6)));
    assert_eq!(shown(&beside(Want::default())), None, "subtitles are off");
    let english = Want { subtitle_languages: list("eng"), show_subtitles: true, ..Want::default() };
    assert_eq!(shown(&beside(english)), None, "the player finds the English ones inside");

    // Too much for the chosen quality, so it is converted: subtitles arrive as files.
    let p = play(Quality::Low, false, Want::default());
    assert_eq!((p.method, p.audio.len(), chosen(&p.audio)), (api::PlayMethod::Transcode, 2, Some(1)));
    assert_eq!(p.subtitles.iter().map(|s| s.stream).collect::<Vec<_>>(), [3, 4]);
    assert_eq!((shown(&p), chosen(&p.drawn), p.drawn.len()), (None, None, 1));
    assert!(p.subtitles.iter().all(|s| s.url.starts_with("http://127.0.0.1:") && !s.url.starts_with(server.address())));

    // The languages from the settings count here too.
    let german =
        Want { audio_languages: list("ger"), subtitle_languages: list("ger"), show_subtitles: true, ..Want::default() };
    let p = play(Quality::Original, true, german.clone());
    assert_eq!((chosen(&p.audio), shown(&p)), (Some(2), Some(4)));
    assert!(p.url.contains("AudioStreamIndex=2") && !p.url.contains("SubtitleStreamIndex"), "{}", p.url);

    // What was picked while watching goes before them; pictures end up in the video itself.
    let p = play(Quality::Original, true, Want { audio: Some(1), subtitle: Some(Some(5)), ..german.clone() });
    assert_eq!((chosen(&p.audio), shown(&p), chosen(&p.drawn)), (Some(1), None, Some(5)));
    assert!(p.url.contains("SubtitleStreamIndex=5"), "{}", p.url);
    let off = play(Quality::Original, true, Want { subtitle: Some(None), ..german });
    assert_eq!((shown(&off), chosen(&off.drawn)), (None, None));

    app.engine.send(Command::Replaced(p));
    let start = Instant::now();
    while server.count("DELETE /Videos/ActiveEncodings") == 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "the server is told to stop converting the old one");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_revoked_token_leads_back_to_signing_in() {
    let (server, dir, app) = fresh(5);
    app.sign_in(&server);
    server.revoke();
    app.engine.send(Command::Home);
    app.wait("sign-out", |e| matches!(e, Event::SignedOut { expired: true, .. }).then_some(()));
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

#[test]
fn several_people_share_a_computer_without_signing_each_other_out() {
    let (server, dir, app) = fresh(20);
    app.sign_in(&server);
    let accounts = |app: &App| {
        app.wait("the accounts", |e| match e {
            Event::Accounts(all) => Some(all.clone()),
            _ => None,
        })
    };
    app.engine.send(Command::Leave);
    app.wait("the sign-in page", |e| matches!(e, Event::SignedOut { expired: false, who: Some(_) }).then_some(()));
    app.engine.send(Command::Connect(server.address().into()));
    let users = app.wait("who there is", |e| match e {
        Event::ServerFound { users, .. } => Some(users.clone()),
        _ => None,
    });
    assert_eq!(
        users.iter().map(|u| (&*u.name, u.has_password)).collect::<Vec<_>>(),
        [("demo", Some(true)), ("Mia", Some(false))]
    );
    app.engine.send(Command::SignIn { name: "Mia".into(), password: Password(String::new()) });
    let all = accounts(&app);
    assert_eq!(all.iter().map(|a| &*a.user_name).collect::<Vec<_>>(), ["demo", "Mia"]);
    let signed_in = |app: &App| {
        app.wait("somebody", |e| match e {
            Event::SignedIn(a) => Some(a.user_name.clone()),
            Event::SignedOut { .. } => Some("nobody".into()),
            _ => None,
        })
    };
    assert_eq!(signed_in(&app), "Mia");
    app.engine.send(Command::SwitchTo(all[0].clone()));
    assert_eq!(signed_in(&app), "demo");
    assert_eq!(server.count("POST /Sessions/Logout"), 0);
    // The interface's settings don't touch the list, whatever they were read with.
    app.engine.send(Command::SaveConfig(Box::new(Config { ask_who: true, ..Config::default() })));
    app.engine.flush().recv().unwrap_err();

    let secrets = app.secrets.clone();
    drop(app);
    let app = App::start(dir.path(), secrets);
    assert_eq!(accounts(&app).len(), 2);
    assert_eq!(signed_in(&app), "nobody", "it asks who it is");
    app.engine.send(Command::SwitchTo(all[1].clone()));
    assert_eq!(signed_in(&app), "Mia");

    app.engine.send(Command::Forget(all[0].clone()));
    assert_eq!(accounts(&app).len(), 1);
    assert_eq!(app.secrets.0.lock().unwrap().len(), 1, "the token went with the account");
    // Without its token an account can still be picked, but has to sign in again.
    app.engine.send(Command::SwitchTo(all[0].clone()));
    app.wait("a question for the password", |e| {
        matches!(e, Event::SignedOut { expired: true, who: Some(a) } if a.user_name == "demo").then_some(())
    });
}
