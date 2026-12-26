//! A made-up Jellyfin server with invented films, painted posters and generated video.
//!
//! It answers the calls JellyVision makes, in the shapes the real one uses, and can pretend to
//! lose its connection. It is for tests and for trying the app; it is not a server.

#![forbid(unsafe_code)]

mod books;
mod office;
mod paint;
mod video;

pub use serde_json::{Value, json};
mod group;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

pub const TOKEN: &str = "test-token";
const MOVIES: &str = "library-movies";
const SHOWS: &str = "library-shows";
const MUSIC: &str = "library-music";
const PLAYLISTS: &str = "library-playlists";
const COLLECTIONS: &str = "library-collections";
const LIVE: &str = "library-live";
const PHOTOS: &str = "library-photos";
const BOOKS: &str = "library-books";
const TICKS: i64 = 10_000_000;

pub struct Server {
    state: Arc<State>,
    address: String,
}

struct State {
    online: AtomicBool,
    office: Mutex<office::Office>,
    /// Whether the account may have files.
    downloads: AtomicBool,
    /// Rejects the token, as after "sign out everywhere".
    revoked: AtomicBool,
    quick_connect_polls: AtomicUsize,
    sessions: AtomicUsize,
    /// Method and path of every request, without the query.
    log: Mutex<Vec<String>>,
    bodies: Mutex<Vec<(String, Value)>>,
    items: Mutex<Vec<Value>>,
    marks: Mutex<Marks>,
    /// What is in each playlist: the entry's own id, then the item's.
    playlists: Mutex<HashMap<String, Vec<(String, String)>>>,
    entries: AtomicUsize,
    /// What is to be recorded: a programme's id, or for a series one of its programmes'.
    timers: Mutex<Vec<(bool, Value)>>,
    /// Those listening on a socket.
    lines: Mutex<Vec<mpsc::Sender<String>>>,
    group: Mutex<Option<group::Group>>,
    /// Another device somebody could control.
    television: Mutex<Value>,
}

#[derive(Default)]
struct Marks {
    favorites: HashSet<String>,
    played: HashSet<String>,
    positions: HashMap<String, i64>,
}

impl Server {
    /// Port 0 picks a free one.
    pub fn start(port: u16, movies: usize) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let address = format!("http://{}", listener.local_addr()?);
        let items = catalogue(movies);
        let mut marks = Marks::default();
        for (n, percent) in [(3, 35), (8, 62), (14, 12), (21, 80)] {
            if let Some(item) = items.iter().filter(|i| i["Type"] == "Movie").nth(n) {
                let ticks = item["RunTimeTicks"].as_i64().unwrap_or(0) * percent / 100;
                marks.positions.insert(text(&item["Id"]), ticks);
            }
        }
        let state = Arc::new(State {
            online: AtomicBool::new(true),
            downloads: AtomicBool::new(true),
            revoked: AtomicBool::new(false),
            quick_connect_polls: AtomicUsize::new(0),
            sessions: AtomicUsize::new(0),
            log: Mutex::default(),
            bodies: Mutex::default(),
            items: Mutex::new(items),
            marks: Mutex::new(marks),
            playlists: Mutex::default(),
            entries: AtomicUsize::new(0),
            office: Mutex::new(office::Office::new()),
            timers: Mutex::default(),
            lines: Mutex::default(),
            group: Mutex::new(Some(group::Group::new("Film night", "Ada"))),
            television: Mutex::new(json!({
                "Id": "session-tv", "UserName": "demo", "Client": "Jellyfin Android TV", "DeviceName": "Bedroom", "DeviceId": "tv",
                "SupportsRemoteControl": true, "PlayState": { "IsPaused": false, "VolumeLevel": 60 },
            })),
        });
        let first = ["movie00005", "series001s1e2", "movie00011", "movie00005"];
        state.new_playlist("Rainy Sundays", &first.map(str::to_owned));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = shared.clone();
                std::thread::spawn(move || drop(serve(stream, &state)));
            }
        });
        Ok(Self { state, address })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Offline, every connection is dropped without an answer.
    pub fn set_online(&self, online: bool) {
        self.state.online.store(online, Ordering::SeqCst);
    }

    pub fn allow_downloads(&self, on: bool) {
        self.state.downloads.store(on, Ordering::SeqCst);
    }

    /// Where an item was left, in the server's own unit.
    pub fn position(&self, id: &str) -> i64 {
        self.state.marks.lock().unwrap().positions.get(id).copied().unwrap_or(0)
    }

    /// Has the account that is signed in run the server, or not.
    pub fn set_administrator(&self, on: bool) {
        self.state.office.lock().unwrap().users[0]["Policy"]["IsAdministrator"] = json!(on);
    }

    /// What the server answers to `GET /{path}`.
    pub fn look(&self, path: &str) -> Value {
        let parts: Vec<&str> = path.split('/').collect();
        self.state.office.lock().unwrap().answer("GET", &parts, &HashMap::new(), &Value::Null).unwrap_or_default()
    }

    pub fn is_played(&self, id: &str) -> bool {
        self.state.marks.lock().unwrap().played.contains(id)
    }

    pub fn revoke(&self) {
        self.state.revoked.store(true, Ordering::SeqCst);
    }

    pub fn remove(&self, id: &str) {
        self.state.items.lock().unwrap().retain(|i| i["Id"] != id);
    }

    /// Says something to everybody on a socket. Returns how many that were.
    pub fn call(&self, kind: &str, data: Value) -> usize {
        let text = json!({ "MessageType": kind, "Data": data }).to_string();
        let mut lines = self.state.lines.lock().unwrap();
        lines.retain(|l| l.send(text.clone()).is_ok());
        lines.len()
    }

    /// Somebody else in the group does something, as if by a request to `SyncPlay/{what}`.
    pub fn other(&self, who: &str, what: &str, body: &Value) {
        self.state.group(who, what, body).expect("something a group understands");
    }

    /// What the group is doing, and where it is in it, in seconds.
    pub fn group(&self) -> Option<(&'static str, f64)> {
        self.state.group.lock().unwrap().as_ref().map(|g| (g.state, g.position() as f64 / 1e7))
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.state.marks.lock().unwrap().favorites.contains(id)
    }

    /// The items of the playlist called `name`, in order.
    pub fn playlist(&self, name: &str) -> Vec<String> {
        let id = self.state.pick(|i| i["Type"] == "Playlist" && i["Name"] == name).pop().map(|i| text(&i["Id"]));
        let playlists = self.state.playlists.lock().unwrap();
        let entries = id.and_then(|id| playlists.get(&id).cloned()).unwrap_or_default();
        entries.into_iter().map(|(_, item)| item).collect()
    }

    /// How many requests so far had this method and path start.
    pub fn count(&self, start: &str) -> usize {
        self.state.log.lock().unwrap().iter().filter(|l| l.starts_with(start)).count()
    }

    /// The JSON bodies posted to `path`, oldest first.
    pub fn posted(&self, path: &str) -> Vec<Value> {
        self.state.bodies.lock().unwrap().iter().filter(|(p, _)| p == path).map(|(_, b)| b.clone()).collect()
    }
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Value,
}

fn serve(mut stream: TcpStream, state: &State) -> std::io::Result<()> {
    if !state.online.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut first = line.split_whitespace().map(str::to_owned);
    let (Some(method), Some(target)) = (first.next(), first.next()) else { return Ok(()) };
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        match line.trim_end().split_once(": ") {
            Some((k, v)) => drop(headers.insert(k.to_lowercase(), v.to_owned())),
            None => break,
        }
    }
    let mut body = vec![0; headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0)];
    reader.read_exact(&mut body)?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let query = query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), decode(v))).collect();
    let request = Request {
        method,
        path: path.to_owned(),
        query,
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    };
    state.log.lock().unwrap().push(format!("{} {}", request.method, request.path));

    let known = request.headers.get("authorization").is_some_and(|a| a.contains(TOKEN));
    let open = ["/System/Info/Public", "/QuickConnect/", "/Users/Authenticate", "/Users/Public", "/UserImage"];
    let allowed = known && !state.revoked.load(Ordering::SeqCst) || open.iter().any(|p| request.path.starts_with(p));
    // Who else lives here needs no password.
    let right = [("demo", "demo"), ("Mia", "")];
    let wrong = request.path == "/Users/AuthenticateByName"
        && !right.iter().any(|(name, word)| request.body["Username"] == *name && request.body["Pw"] == *word);
    if !allowed || wrong {
        return reply(&mut stream, "401 Unauthorized", "text/plain", b"");
    }
    if request.path == "/socket" {
        return listen(stream, state, &request);
    }
    if request.path.contains("/Subtitles/") {
        let words = b"1\n00:00:00,000 --> 02:00:00,000\nThe sea keeps its own time.\n";
        return reply(&mut stream, "200 OK", "text/plain", words);
    }
    if let Some((_, sheet)) = request.path.split_once("/Trickplay/320/") {
        let sheet = sheet.trim_end_matches(".jpg").parse().unwrap_or(0);
        return reply(&mut stream, "200 OK", "image/png", &paint::sheet(sheet));
    }
    // A converted video is the same one, under the address real servers use for them.
    if request.method == "GET" && request.path.to_lowercase().starts_with("/videos/") {
        let id = request.path.split('/').nth(2).unwrap_or_default();
        let ticks =
            state.pick(|i| i["Id"] == id).first().and_then(|i| i["RunTimeTicks"].as_i64()).unwrap_or(600 * TICKS);
        return video::serve(&mut stream, (ticks / TICKS) as usize, request.headers.get("range").map(String::as_str));
    }
    if request.path.starts_with("/Audio/") && request.path.ends_with("/stream") {
        return video::song(&mut stream, request.headers.get("range").map(String::as_str));
    }
    if request.path == "/UserImage" {
        let id = request.query.get("userId").map_or("", String::as_str);
        return reply(&mut stream, "200 OK", "image/png", &paint::picture(id, "Primary", 160));
    }
    if request.path.contains("/Images/") {
        let width = request.query.get("maxWidth").and_then(|w| w.parse().ok()).unwrap_or(300);
        let part = |n| request.path.split('/').nth(n).unwrap_or_default();
        return reply(&mut stream, "200 OK", "image/png", &paint::picture(part(2), part(4), width));
    }
    if let Some(id) = request.path.strip_prefix("/Items/").and_then(|p| p.strip_suffix("/Download")) {
        if !state.downloads.load(Ordering::SeqCst) {
            return reply(&mut stream, "403 Forbidden", "text/plain", b"");
        }
        let path = state.pick(|i| i["Id"] == id).pop().map(|i| text(&i["Path"])).unwrap_or_default();
        return reply(&mut stream, "200 OK", "application/octet-stream", &books::file(id, &path));
    }
    if request.path == "/System/Logs/Log" {
        let line = |n: usize| {
            format!("[2026-12-25 {:02}:{:02}:00.000 +00:00] [INF] Line {n} of the log\n", n / 60 % 24, n % 60)
        };
        let lines: String = (1..=400).map(line).collect();
        return reply(&mut stream, "200 OK", "text/plain", lines.as_bytes());
    }
    let answer = state.answer(&request);
    // Only now, so that whoever sees it here can count on its effects.
    if !request.body.is_null() {
        state.bodies.lock().unwrap().push((request.path.clone(), request.body.clone()));
    }
    match answer {
        Some(Value::Null) => reply(&mut stream, "204 No Content", "application/json", b""),
        Some(answer) => reply(&mut stream, "200 OK", "application/json", answer.to_string().as_bytes()),
        None => reply(&mut stream, "404 Not Found", "text/plain", b""),
    }
}

/// Holds a socket open, passing on what is to be said on it.
fn listen(mut stream: TcpStream, state: &State, request: &Request) -> std::io::Result<()> {
    use tungstenite::{Message, WebSocket, handshake::derive_accept_key, protocol::Role};
    let key = request.headers.get("sec-websocket-key").map(String::as_str).unwrap_or_default();
    let accept = derive_accept_key(key.as_bytes());
    let head = format!(
        "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    stream.set_read_timeout(Some(std::time::Duration::from_millis(10)))?;
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);
    let (line, said) = mpsc::channel();
    let _ = line.send(json!({ "MessageType": "ForceKeepAlive", "Data": 60 }).to_string());
    state.lines.lock().unwrap().push(line);
    while state.online.load(Ordering::SeqCst) {
        for text in said.try_iter() {
            socket.send(Message::text(text)).map_err(std::io::Error::other)?;
        }
        match socket.read() {
            Ok(Message::Text(text)) => state.log.lock().unwrap().push(format!("SOCKET {text}")),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    Ok(())
}

fn reply(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}

fn decode(s: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let hex: String = bytes.by_ref().take(2).map(char::from).collect();
                u8::from_str_radix(&hex, 16).unwrap_or(b'?')
            }
            b => b,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn page(items: Vec<Value>) -> Value {
    json!({ "TotalRecordCount": items.len(), "Items": items })
}

impl State {
    fn new_playlist(&self, name: &str, items: &[String]) -> String {
        let id = format!("playlist{}", self.playlists.lock().unwrap().len());
        self.playlists.lock().unwrap().insert(id.clone(), Vec::new());
        self.items.lock().unwrap().push(json!({
            "Id": id, "Name": name, "SortName": name.to_lowercase(), "Type": "Playlist", "ImageTags": { "Primary": "t1" },
            "DateCreated": "2026-05-01T12:00:00.0000000Z",
        }));
        self.fill_playlist(&id, items);
        id
    }

    /// Like the real one, puts all of its episodes in for a series.
    fn fill_playlist(&self, id: &str, items: &[String]) {
        for item in items {
            let episodes = self.pick(|i| i["Type"] == "Episode" && i["SeriesId"] == *item);
            let ids = if episodes.is_empty() {
                vec![item.clone()]
            } else {
                episodes.iter().map(|e| text(&e["Id"])).collect()
            };
            for item in ids {
                let entry = format!("entry{}", self.entries.fetch_add(1, Ordering::SeqCst));
                if let Some(list) = self.playlists.lock().unwrap().get_mut(id) {
                    list.push((entry, item));
                }
            }
        }
    }

    fn say(&self, all: Vec<(&'static str, Value)>) {
        let lines = self.lines.lock().unwrap();
        for (kind, data) in all {
            let text = json!({ "MessageType": kind, "Data": data }).to_string();
            for line in lines.iter() {
                let _ = line.send(text.clone());
            }
        }
    }

    fn group(&self, who: &str, what: &str, body: &Value) -> Option<Value> {
        let mut open = self.group.lock().unwrap();
        // The app is only told once it has come in.
        let us = |g: &group::Group| g.people.iter().any(|p| p == group::US);
        match what {
            "Ping" => {}
            "New" => {
                let g = open.insert(group::Group::new(body["GroupName"].as_str()?, who));
                self.say(vec![group::Group::update("GroupJoined", g.info())]);
            }
            "Join" => {
                let Some(g) = open.as_mut().filter(|_| body["GroupId"] == "group1") else {
                    self.say(vec![group::Group::update("GroupDoesNotExist", json!(""))]);
                    return Some(Value::Null);
                };
                g.people.push(who.into());
                if who == group::US {
                    let mut all = vec![group::Group::update("GroupJoined", g.info())];
                    all.extend(g.welcome(who));
                    self.say(all);
                } else {
                    self.say(vec![group::Group::update("UserJoined", json!(who))]);
                }
            }
            "Leave" => {
                let g = open.as_mut()?;
                let heard = us(g);
                g.people.retain(|p| p != who);
                if heard {
                    let kind = if who == group::US { "GroupLeft" } else { "UserLeft" };
                    self.say(vec![group::Group::update(kind, json!(who))]);
                }
                if g.people.is_empty() {
                    *open = None;
                }
            }
            _ => {
                let g = open.as_mut()?;
                let all = g.act(who, what, body)?;
                if us(g) {
                    self.say(all);
                }
            }
        }
        Some(Value::Null)
    }

    fn answer(&self, r: &Request) -> Option<Value> {
        let parts: Vec<&str> = r.path.trim_matches('/').split('/').collect();
        let auth = || {
            let user = if r.body["Username"] == "Mia" { &people()[1] } else { &people()[0] };
            json!({ "User": user, "AccessToken": TOKEN, "ServerId": "testserver" })
        };
        let names: Vec<String> = parts.iter().map(|p| decode(p)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let office = self.office.lock().unwrap().answer(&r.method, &names, &r.query, &r.body);
        if office.is_some() {
            return office;
        }
        Some(match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["System", "Info", "Public"]) => {
                json!({ "Id": "testserver", "ServerName": "Living Room", "Version": "10.11.0" })
            }
            ("GET", ["Users", "Public"]) => json!(people()),
            ("GET", ["QuickConnect", "Enabled"]) => json!(true),
            ("POST", ["QuickConnect", "Initiate"]) => {
                self.quick_connect_polls.store(0, Ordering::SeqCst);
                json!({ "Code": "482913", "Secret": "qc-secret", "Authenticated": false })
            }
            ("GET", ["QuickConnect", "Connect"]) => {
                let polls = self.quick_connect_polls.fetch_add(1, Ordering::SeqCst);
                json!({ "Code": "482913", "Secret": "qc-secret", "Authenticated": polls >= 1 })
            }
            ("POST", ["Users", "AuthenticateWithQuickConnect"]) => auth(),
            ("POST", ["Users", "AuthenticateByName"]) => auth(),
            ("GET", ["UserViews"]) => page(vec![
                json!({ "Id": MOVIES, "Name": "Films", "Type": "CollectionFolder", "CollectionType": "movies" }),
                json!({ "Id": SHOWS, "Name": "Series", "Type": "CollectionFolder", "CollectionType": "tvshows" }),
                json!({ "Id": MUSIC, "Name": "Music", "Type": "CollectionFolder", "CollectionType": "music" }),
                json!({ "Id": PLAYLISTS, "Name": "Playlists", "Type": "CollectionFolder", "CollectionType": "playlists" }),
                json!({ "Id": COLLECTIONS, "Name": "Preserved Collections", "Type": "CollectionFolder", "CollectionType": "boxsets" }),
                json!({ "Id": PHOTOS, "Name": "Photos", "Type": "CollectionFolder", "CollectionType": "homevideos" }),
                json!({ "Id": BOOKS, "Name": "Books", "Type": "CollectionFolder", "CollectionType": "books" }),
                json!({ "Id": LIVE, "Name": "Live TV", "Type": "UserView", "CollectionType": "livetv" }),
            ]),
            ("GET", ["Items"]) => self.query(r),
            ("GET", ["Artists"]) => page(self.pick(|i| i["Type"] == "MusicArtist" && named(i, r))),
            ("GET", ["Artists", "AlbumArtists"]) => page(self.pick(|i| i["Type"] == "MusicArtist")),
            ("GET", ["Items", _, "InstantMix"]) => {
                page(self.pick(|i| i["Type"] == "Audio").into_iter().step_by(7).take(12).collect())
            }
            ("GET", ["Audio", id, "Lyrics"]) => {
                let song = self.pick(|i| i["Id"] == *id && i["HasLyrics"] == true).pop()?;
                let words = [
                    "The tide went out at four",
                    "and left the lamp alone",
                    "",
                    "Nobody wound the clock",
                    "Nobody came back home",
                    "So sing it to the harbour",
                    "sing it to the foam",
                    "The tide comes in at ten",
                    "and brings the morning on",
                ];
                let line = |(n, text): (usize, &&str)| json!({ "Text": text, "Start": (n as i64 * 6 + 2) * TICKS });
                json!({ "Metadata": { "Title": song["Name"] }, "Lyrics": words.iter().enumerate().map(line).collect::<Vec<_>>() })
            }
            ("GET", ["Persons"]) => page(self.pick(|i| i["Type"] == "Person" && named(i, r))),
            ("DELETE", ["Videos", "ActiveEncodings"]) => Value::Null,
            ("GET", ["Items", "Latest"]) => {
                let kind = match r.query.get("parentId").map(String::as_str) {
                    Some(MOVIES) => "Movie",
                    Some(MUSIC) => "MusicAlbum",
                    Some(PHOTOS) => "Photo",
                    Some(BOOKS) => "Book",
                    _ => "Series",
                };
                json!(self.pick(|i| i["Type"] == kind).into_iter().skip(5).take(20).collect::<Vec<_>>())
            }
            ("GET", ["Items", id]) => self.pick(|i| i["Id"] == *id).pop()?,
            ("GET", ["Items", _, "Similar"]) => {
                page(self.pick(|i| i["Type"] == "Movie").into_iter().skip(40).take(12).collect())
            }
            ("GET", ["Items", id, "LocalTrailers"]) => {
                json!(self.pick(|i| i["OwnerId"] == *id && i["Type"] == "Trailer"))
            }
            ("GET", ["Items", id, "SpecialFeatures"]) => {
                json!(self.pick(|i| i["OwnerId"] == *id && i["Type"] == "Video"))
            }
            ("POST", ["Items", id, "PlaybackInfo"]) => {
                let mut sources = self.pick(|i| i["Id"] == *id).pop()?["MediaSources"].as_array()?.clone();
                // Asked about one version, a server only answers for that.
                let asked = &r.body["MediaSourceId"];
                sources.retain(|s| asked.is_null() || s["Id"] == *asked);
                let session = format!("session{}", self.sessions.fetch_add(1, Ordering::SeqCst) + 1);
                for source in &mut sources {
                    let fits = source["Bitrate"].as_i64() <= r.body["MaxStreamingBitrate"].as_i64();
                    let direct = r.body["EnableDirectPlay"] == true && fits;
                    source["SupportsDirectPlay"] = json!(direct);
                    for s in source["MediaStreams"].as_array_mut()?.iter_mut().filter(|s| s["IsExternal"] == true) {
                        s["DeliveryUrl"] = json!(format!("/Videos/{id}/{id}/Subtitles/{}/0/Stream.subrip", s["Index"]));
                    }
                    if text(&source["Name"]) == "Aerial" {
                        source["LiveStreamId"] = json!(format!("live-{session}"));
                    }
                    if !direct {
                        convert(source, id, &session, &r.body, fits);
                    }
                }
                json!({ "MediaSources": sources, "PlaySessionId": session })
            }
            ("GET", ["LiveTv", "Channels"]) => page(self.pick(|i| i["Type"] == "TvChannel")),
            ("GET", ["LiveTv", "Programs"]) => {
                let at = |name: &str| r.query.get(name).and_then(|t| t.parse::<jiff::Timestamp>().ok());
                page(self.on_air(at("minEndDate")?.as_second(), at("maxStartDate")?.as_second()))
            }
            ("GET", ["LiveTv", "Recordings"]) => page(self.pick(|i| i["IsRecording"] == true)),
            ("GET", ["LiveTv", "Timers", "Defaults"]) => {
                let (_, now) = r.query.get("programId")?.split_once('x')?;
                let (length, n) = now.split_once('x')?;
                let start = length.parse::<i64>().ok()? * n.parse::<i64>().ok()?;
                let show = self.on_air(start, start + 1).into_iter().find(|p| p["Id"] == r.query["programId"])?;
                json!({ "ProgramId": show["Id"], "Name": show["Name"], "ChannelId": show["ChannelId"], "PrePaddingSeconds": 60,
                    "ChannelName": show["ChannelName"], "StartDate": show["StartDate"], "EndDate": show["EndDate"] })
            }
            ("GET", ["LiveTv", kind @ ("Timers" | "SeriesTimers")]) => {
                let all = self.timers.lock().unwrap();
                page(all.iter().filter(|t| t.0 == (*kind == "SeriesTimers")).map(|t| t.1.clone()).collect())
            }
            ("POST", ["LiveTv", kind @ ("Timers" | "SeriesTimers")]) => {
                let mut timer = r.body.clone();
                timer["Id"] = json!(format!("timer{}", self.entries.fetch_add(1, Ordering::SeqCst)));
                timer["Status"] = json!("New");
                self.timers.lock().unwrap().push((*kind == "SeriesTimers", timer));
                Value::Null
            }
            ("DELETE", ["LiveTv", "Timers" | "SeriesTimers", id]) => {
                self.timers.lock().unwrap().retain(|t| t.1["Id"] != *id);
                Value::Null
            }
            ("POST", ["LiveStreams", "Close"]) => {
                self.bodies.lock().unwrap().push((r.path.clone(), json!(r.query.get("liveStreamId"))));
                Value::Null
            }
            ("GET", ["UserItems", "Resume"]) => {
                let media = r.query.get("mediaTypes").map_or("Video", String::as_str);
                page(self.pick(|i| {
                    let kind = match i["Type"].as_str() {
                        Some("Book") => "Book",
                        Some("Audio" | "AudioBook") => "Audio",
                        _ => "Video",
                    };
                    kind == media && i["UserData"]["PlaybackPositionTicks"] != 0
                }))
            }
            ("POST", ["UserItems", id, "UserData"]) => {
                let ticks = r.body["PlaybackPositionTicks"].as_i64()?;
                let mut marks = self.marks.lock().unwrap();
                marks.positions.insert((*id).into(), ticks);
                if r.body["Played"] == false {
                    marks.played.remove(*id);
                }
                drop(marks);
                self.pick(|i| i["Id"] == *id).pop()?["UserData"].clone()
            }
            ("GET", ["Shows", "NextUp"]) => page(
                self.pick(|i| i["Type"] == "Episode" && i["IndexNumber"] == 4 && i["ParentIndexNumber"] == 1)
                    .into_iter()
                    .take(8)
                    .collect(),
            ),
            ("GET", ["Shows", id, what]) => {
                let kind = if *what == "Seasons" { "Season" } else { "Episode" };
                page(self.pick(|i| i["Type"] == kind && i["SeriesId"] == *id))
            }
            ("POST", ["Playlists"]) => {
                let ids: Vec<_> = r.body["Ids"].as_array()?.iter().map(text).collect();
                json!({ "Id": self.new_playlist(r.body["Name"].as_str()?, &ids) })
            }
            ("POST", ["Playlists", id, "Items"]) => {
                self.fill_playlist(id, &r.query.get("ids")?.split(',').map(str::to_owned).collect::<Vec<_>>());
                Value::Null
            }
            ("GET", ["Playlists", id, "Items"]) => {
                let entries = self.playlists.lock().unwrap().get(*id)?.clone();
                let found = entries.into_iter().filter_map(|(entry, item)| {
                    let mut item = self.pick(|i| i["Id"] == *item).pop()?;
                    item["PlaylistItemId"] = json!(entry);
                    Some(item)
                });
                page(found.collect())
            }
            ("DELETE", ["Playlists", id, "Items"]) => {
                let gone: Vec<&str> = r.query.get("entryIds")?.split(',').collect();
                self.playlists.lock().unwrap().get_mut(*id)?.retain(|(entry, _)| !gone.contains(&entry.as_str()));
                Value::Null
            }
            ("POST", ["Playlists", id, "Items", entry, "Move", to]) => {
                let mut all = self.playlists.lock().unwrap();
                let list = all.get_mut(*id)?;
                let moved = list.remove(list.iter().position(|(e, _)| e == entry)?);
                list.insert(to.parse::<usize>().ok()?.min(list.len()), moved);
                Value::Null
            }
            ("GET", ["MediaSegments", _]) => {
                page(vec![json!({ "Type": "Intro", "StartTicks": 5 * TICKS, "EndTicks": 25 * TICKS })])
            }
            (method, [kind @ ("UserFavoriteItems" | "UserPlayedItems"), id]) => {
                let mut marks = self.marks.lock().unwrap();
                let set = if *kind == "UserFavoriteItems" { &mut marks.favorites } else { &mut marks.played };
                if method == "POST" {
                    set.insert((*id).into());
                    if *kind == "UserPlayedItems" {
                        marks.positions.remove(*id);
                    }
                } else {
                    set.remove(*id);
                }
                drop(marks);
                self.pick(|i| i["Id"] == *id).pop()?["UserData"].clone()
            }
            ("GET", ["GetUtcTime"]) => {
                let now = group::stamp(group::now());
                json!({ "RequestReceptionTime": now, "ResponseTransmissionTime": now })
            }
            ("GET", ["SyncPlay", "List"]) => {
                json!(self.group.lock().unwrap().iter().map(group::Group::info).collect::<Vec<_>>())
            }
            ("POST", ["SyncPlay", what]) => self.group(group::US, what, &r.body)?,
            ("GET", ["Sessions"]) => json!([self.television.lock().unwrap().clone()]),
            ("POST", ["Sessions", "session-tv", rest @ ..]) => {
                let mut tv = self.television.lock().unwrap();
                match rest {
                    ["Playing"] => {
                        let id = r.query.get("itemIds")?;
                        let ticks = r.query.get("startPositionTicks").and_then(|t| t.parse::<i64>().ok());
                        tv["NowPlayingItem"] = self.pick(|i| i["Id"] == *id).pop()?;
                        tv["PlayState"]["PositionTicks"] = json!(ticks);
                    }
                    ["Playing", "PlayPause"] => {
                        tv["PlayState"]["IsPaused"] = json!(tv["PlayState"]["IsPaused"] != true);
                    }
                    ["Playing", "Stop"] => tv["NowPlayingItem"] = Value::Null,
                    ["Command"] => {
                        tv["PlayState"]["VolumeLevel"] =
                            json!(r.body["Arguments"]["Volume"].as_str()?.parse::<i32>().ok()?)
                    }
                    _ => {}
                }
                Value::Null
            }
            ("POST", ["Sessions", "Playing", "Stopped"]) => {
                let position = r.body["PositionTicks"].as_i64().unwrap_or(0);
                self.marks.lock().unwrap().positions.insert(text(&r.body["ItemId"]), position);
                Value::Null
            }
            ("POST", ["Sessions", ..]) => Value::Null,
            _ => return None,
        })
    }

    /// Every channel has programmes of one length, from ever to ever.
    fn on_air(&self, from: i64, to: i64) -> Vec<Value> {
        const SHOWS: [&str; 9] = [
            "Morning Tide",
            "News at the Hour",
            "The Harbour Desk",
            "Bread and Salt",
            "Night Ferry",
            "Weather Room",
            "Letters Home",
            "Championship Rowing",
            "The Long Winter",
        ];
        let timers = self.timers.lock().unwrap().clone();
        let mut out = Vec::new();
        for (c, channel) in self.pick(|i| i["Type"] == "TvChannel").iter().enumerate() {
            // The last one is on the air, but nobody knows with what.
            let Some(length) = [1800, 3600, 5400, 2700].get(c % 4).filter(|_| c != 11) else { continue };
            for n in from.div_euclid(*length)..=(to - 1).div_euclid(*length) {
                let id = format!("show{c}x{length}x{n}");
                let name = SHOWS[(c * 4 + n.rem_euclid(9) as usize) % 9];
                let stamp = |t: i64| jiff::Timestamp::from_second(t).map(|t| t.to_string()).unwrap_or_default();
                let timer = |series: bool| {
                    let same = |t: &&(bool, Value)| {
                        t.0 == series && if series { t.1["Name"] == name } else { t.1["ProgramId"] == *id }
                    };
                    timers.iter().find(same).map(|t| t.1["Id"].clone())
                };
                out.push(json!({
                    "Id": id, "Name": name, "Type": "Program", "ChannelId": channel["Id"], "ChannelName": channel["Name"],
                    "StartDate": stamp(n * length), "EndDate": stamp((n + 1) * length), "IsSeries": name != "Championship Rowing",
                    "EpisodeTitle": if n % 2 == 0 { json!(format!("Part {}", n % 40 + 1)) } else { Value::Null },
                    "Overview": "What the town talks about, told by those who were there.",
                    "TimerId": timer(false), "SeriesTimerId": timer(true),
                }));
            }
        }
        out
    }

    fn pick(&self, matches: impl Fn(&Value) -> bool) -> Vec<Value> {
        let marks = self.marks.lock().unwrap();
        let mut found = Vec::new();
        for item in self.items.lock().unwrap().iter() {
            let id = text(&item["Id"]);
            let position = marks.positions.get(&id).copied().unwrap_or(0);
            let mut item = item.clone();
            item["UserData"] = json!({
                "IsFavorite": marks.favorites.contains(&id),
                "Played": marks.played.contains(&id),
                "PlaybackPositionTicks": position,
                "PlayedPercentage": item["RunTimeTicks"].as_i64().filter(|_| position > 0).map(|t| position as f64 * 100.0 / t as f64),
            });
            if matches(&item) {
                found.push(item);
            }
        }
        found
    }

    fn query(&self, r: &Request) -> Value {
        let number = |k: &str| r.query.get(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        // Nothing here ever changes its save date, so a delta is always empty.
        // Except for playlists, which are made while the app runs.
        let playlists = r.query.get("includeItemTypes").is_some_and(|k| k == "Playlist");
        if !playlists && r.query.contains_key("minDateLastSaved") || r.query.contains_key("minDateLastSavedForUser") {
            return page(Vec::new());
        }
        if let Some(ids) = r.query.get("ids") {
            return page(self.pick(|i| ids.split(',').any(|id| i["Id"] == id)));
        }
        let parent = r.query.get("parentId").map_or("", String::as_str);
        if let Some(collection) = self.pick(|i| i["Type"] == "BoxSet" && i["Id"] == parent).pop() {
            let ids = collection["Contains"].as_array().cloned().unwrap_or_default();
            return page(ids.iter().filter_map(|id| self.pick(|i| i["Id"] == *id).pop()).collect());
        }
        let artist = r.query.get("albumArtistIds").or(r.query.get("artistIds"));
        let kinds = r.query.get("includeItemTypes").cloned().unwrap_or_default();
        let person = r.query.get("personIds");
        let all = self.pick(|i| {
            kinds.split(',').any(|k| i["Type"] == k)
                && named(i, r)
                && (!parent.starts_with("photoalbum") || i["ParentId"] == parent)
                && (parent != PHOTOS || i["OwnerId"].is_null())
                && (i["Type"] != "Audio" || !parent.starts_with("album") || i["AlbumId"] == parent)
                && artist
                    .is_none_or(|a| i["AlbumArtists"].as_array().is_some_and(|all| all.iter().any(|x| x["Id"] == *a)))
                && person.is_none_or(|p| i["People"].as_array().is_some_and(|all| all.iter().any(|x| x["Id"] == *p)))
        });
        let total = all.len();
        let limit = if r.query.contains_key("limit") { number("limit") } else { usize::MAX };
        let items: Vec<_> = all.into_iter().skip(number("startIndex")).take(limit).collect();
        json!({ "Items": items, "TotalRecordCount": total })
    }
}

fn people() -> [Value; 2] {
    [
        json!({ "Id": "user1", "Name": "demo", "HasPassword": true }),
        json!({ "Id": "user2", "Name": "Mia", "HasPassword": false, "PrimaryImageTag": "u1" }),
    ]
}

/// Whether the item's name has what was searched for in it, if anything was.
fn named(item: &Value, r: &Request) -> bool {
    r.query.get("searchTerm").is_none_or(|t| text(&item["Name"]).to_lowercase().contains(&t.to_lowercase()))
}

/// Has a source converted, by the rules of a real server: one sound track, and no subtitles in
/// the video. The profile says which kinds the player fetches as files; others are drawn in.
fn convert(source: &mut Value, id: &str, session: &str, body: &Value, fits: bool) {
    // Numbers only count for the source they were meant for.
    let ours = body["MediaSourceId"] == source["Id"];
    let asked = |name: &str| body[name].as_i64().filter(|_| ours);
    let audio = asked("AudioStreamIndex").unwrap_or(1);
    let subtitle = asked("SubtitleStreamIndex").filter(|n| *n >= 0);
    let mut url = format!("/videos/{id}/master.m3u8?AudioStreamIndex={audio}&PlaySessionId={session}");
    let profiles = body["DeviceProfile"]["SubtitleProfiles"].as_array().cloned().unwrap_or_default();
    for s in source["MediaStreams"].as_array_mut().into_iter().flatten().filter(|s| s["Type"] == "Subtitle") {
        let (codec, index) = (s["Codec"].clone(), s["Index"].clone());
        if profiles.iter().any(|p| p["Method"] == "External" && p["Format"] == codec) {
            s["DeliveryUrl"] = json!(format!("/Videos/{id}/{id}/Subtitles/{index}/0/Stream.{}", text(&codec)));
        } else if subtitle == index.as_i64() {
            url += &format!("&SubtitleStreamIndex={index}&SubtitleMethod=Encode");
        }
    }
    url += "&VideoCodec=h264,hevc&AudioCodec=aac,ac3&VideoBitrate=7808000&AudioBitrate=192000";
    if !fits {
        url += "&TranscodeReasons=ContainerBitrateExceedsLimit";
    }
    source["TranscodingUrl"] = json!(url);
}

/// A picture every ten seconds, a hundred to a sheet, as the server makes them.
fn trickplay(id: &str) -> Value {
    json!({ id: { "320": { "Width": 320, "Height": 180, "TileWidth": 10, "TileHeight": 10,
        "ThumbnailCount": 720, "Interval": 10_000, "Bandwidth": 1000 } } })
}

/// The same films every time, so tests and renders can be compared.
fn catalogue(movies: usize) -> Vec<Value> {
    const FIRST: [&str; 20] = [
        "Silent",
        "Amber",
        "Northern",
        "Paper",
        "Hollow",
        "Electric",
        "Distant",
        "Velvet",
        "Broken",
        "Midnight",
        "Glass",
        "Wandering",
        "Golden",
        "Forgotten",
        "Crimson",
        "Restless",
        "Salt",
        "Winter",
        "Lunar",
        "Quiet",
    ];
    const SECOND: [&str; 17] = [
        "Harbour",
        "Orchard",
        "Signal",
        "Lanterns",
        "Meridian",
        "Cartographer",
        "Tide",
        "Observatory",
        "Parade",
        "Kingdom",
        "Garden",
        "Frequency",
        "Horizon",
        "Letters",
        "Machine",
        "Voyage",
        "Embers",
    ];
    const STUDIOS: [&str; 5] = ["Blue Door", "Northlight", "Paper Lantern", "Salt & Stone", "Tidewater"];
    const GENRES: [&str; 8] =
        ["Drama", "Adventure", "Science Fiction", "Mystery", "Comedy", "Thriller", "Fantasy", "Romance"];
    const PLOT: &str = "When a lighthouse keeper finds a map to a town that no longer exists, an old promise pulls three \
        strangers across a frozen coast. What waits at the end is not what any of them set out to find.";
    let title = |n: usize| {
        let name = format!("{} {}", FIRST[n % 20], SECOND[(n * 7 + n / 20) % 17]);
        if n >= 340 { format!("{name} {}", n / 340 + 1) } else { name }
    };
    let people: Vec<Value> = ["Mara Lindqvist", "Tobias Okafor", "Ines Valcourt", "Jun Hayashida", "Petra Novak", "Elio Marchetti"]
        .iter()
        .enumerate()
        .map(|(n, name)| json!({
            "Id": format!("person{n}"), "Name": name, "Type": if n == 0 { "Director" } else { "Actor" },
            "Role": if n == 0 { "" } else { ["Ada", "The Keeper", "Ruth", "Captain Voss", "Sam"][n - 1] }, "PrimaryImageTag": "p",
        }))
        .collect();
    let sources = |id: &str| {
        json!([{
            "Id": id, "Name": "Original", "Container": "mkv", "Size": 24_500_000_000i64, "Bitrate": 32_000_000,
            "SupportsDirectPlay": true, "SupportsTranscoding": true,
            "MediaStreams": [
                { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 2160, "VideoRangeType": "HDR10", "DisplayTitle": "4K HEVC HDR10" },
                { "Type": "Audio", "Index": 1, "Codec": "eac3", "Channels": 6, "Language": "eng", "DisplayTitle": "English - Dolby Digital+ 5.1", "IsDefault": true },
                { "Type": "Audio", "Index": 2, "Codec": "ac3", "Channels": 6, "Language": "ger", "DisplayTitle": "German - Dolby Digital 5.1" },
                { "Type": "Subtitle", "Index": 3, "Codec": "subrip", "Language": "eng", "DisplayTitle": "English - SUBRIP" },
                { "Type": "Subtitle", "Index": 4, "Codec": "subrip", "Language": "ger", "DisplayTitle": "German - SUBRIP" },
                { "Type": "Subtitle", "Index": 5, "Codec": "dvdsub", "Language": "fre", "DisplayTitle": "French - DVDSUB" }
            ]
        }])
    };
    let common = |id: &str, name: &str, n: usize| {
        json!({
            "Id": id, "Name": name, "SortName": name.to_lowercase(), "Overview": PLOT,
            "Genres": [GENRES[n % 8], GENRES[(n * 3 + 1) % 8]], "Studios": [{ "Name": STUDIOS[n * 3 % 5], "Id": "s" }],
            "ProductionYear": 2026 - (n * 5 % 40),
            "CommunityRating": 6.0 + (n * 7 % 35) as f64 / 10.0, "OfficialRating": (["PG-13", "R", "PG", "TV-14"][n % 4]),
            "DateCreated": format!("2026-{:02}-{:02}T12:00:00.0000000Z", 12 - n / 28 % 12, 28 - n % 28),
            "ImageTags": { "Primary": "t1", "Thumb": "t1" }, "BackdropImageTags": ["b1"], "People": people,
        })
    };
    let with = |mut item: Value, extra: Value| {
        if let (Some(item), Value::Object(extra)) = (item.as_object_mut(), extra) {
            item.extend(extra);
        }
        item
    };
    let chapters: Vec<_> = ["The lighthouse", "A map", "Out to sea", "The frozen coast", ""]
        .iter()
        .zip(0..)
        .map(|(name, n)| json!({ "StartPositionTicks": n * 900 * TICKS, "Name": name }))
        .collect();
    let mut all = Vec::new();
    for n in 0..movies {
        let id = format!("movie{n:05}");
        let extra = json!({
            "Type": "Movie", "RunTimeTicks": (80 + n as i64 * 13 % 75) * 60 * TICKS, "Taglines": ["Some maps lead home."],
            "MediaSources": sources(&id), "Chapters": chapters, "Trickplay": trickplay(&id),
        });
        let mut film = with(common(&id, &title(n), n), extra);
        // Some have a subtitle file beside them that doesn't say what language it is in.
        if let Some(streams) = film["MediaSources"][0]["MediaStreams"].as_array_mut().filter(|_| n % 10 == 3) {
            streams.push(json!({
                "Type": "Subtitle", "Index": 6, "Codec": "subrip", "IsExternal": true,
                "DisplayTitle": "Undefined - SUBRIP - External",
            }));
        }
        // And some are there twice, the smaller one second.
        if n % 10 == 6 {
            let mut small = film["MediaSources"][0].clone();
            small["Id"] = json!(format!("{id}-small"));
            small["Name"] = json!("Festival cut");
            small["Bitrate"] = json!(6_000_000);
            small["Size"] = json!(4_300_000_000i64);
            small["MediaStreams"][0] = json!({
                "Type": "Video", "Index": 0, "Codec": "h264", "Width": 1920, "Height": 1080, "VideoRangeType": "SDR",
                "BitRate": 5_600_000, "Profile": "High", "RealFrameRate": 23.976, "BitDepth": 8,
            });
            film["MediaSources"][0]["Name"] = json!("4K");
            film["MediaSources"].as_array_mut().expect("made above").push(small);
        }
        all.push(film);
    }
    // One film with everything, and one that only knows where a trailer is.
    if movies > 3 {
        for (n, (name, kind, extra)) in [
            ("Theatrical Trailer", "Trailer", "Trailer"),
            ("Building the Lighthouse", "Video", "BehindTheScenes"),
            ("The Other Ending", "Video", "DeletedScene"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("extra{n}");
            let extra = json!({
                "Type": kind, "ExtraType": extra, "OwnerId": "movie00001", "MediaSources": sources(&id),
                "RunTimeTicks": (140 + n as i64 * 95) * TICKS, "People": [],
            });
            all.push(with(common(&id, name, n + 5), extra));
        }
        all[2]["RemoteTrailers"] = json!([
            { "Url": "file:///C:/Windows/notepad.exe", "Name": "Not one" },
            { "Url": "https://example.com/trailer", "Name": "Trailer" },
        ]);
    }
    for s in 0..36 {
        let series = format!("series{s:03}");
        let name = title(s * 9 + 211);
        all.push(with(
            common(&series, &name, s + 3),
            json!({ "Type": "Series", "Status": "Continuing", "ChildCount": 2 }),
        ));
        for season in 1..=2 {
            let season_id = format!("{series}s{season}");
            let season_name = format!("Season {season}");
            all.push(json!({
                "Id": season_id, "Name": season_name, "Type": "Season", "SeriesId": series, "SeriesName": name,
                "IndexNumber": season, "ImageTags": { "Primary": "t1" },
            }));
            for episode in 1..=8 {
                let id = format!("{season_id}e{episode}");
                let title = title(s * 31 + season * 11 + episode);
                let extra = json!({
                    "Type": "Episode", "SeriesId": series, "SeriesName": name, "SeasonId": season_id, "SeasonName": season_name,
                    "IndexNumber": episode, "ParentIndexNumber": season, "RunTimeTicks": (42 + episode as i64) * 60 * TICKS,
                    "ParentBackdropItemId": series, "ParentBackdropImageTags": ["b1"], "SeriesPrimaryImageTag": "t1",
                    "BackdropImageTags": [], "MediaSources": sources(&id), "Chapters": chapters,
                    "Trickplay": trickplay(&id),
                });
                all.push(with(common(&id, &title, episode + s), extra));
            }
        }
    }
    // The third artist's songs have no words written down.
    for (a, name) in ["The Harbour Lights", "Ines Valcourt Quartet", "Paper Kites"].iter().enumerate() {
        let artist = format!("artist{a}");
        let artists = json!([{ "Id": artist, "Name": name }]);
        let mut person = common(&artist, name, a + 2);
        person["People"] = json!([]);
        person["ProductionYear"] = Value::Null;
        all.push(with(person, json!({ "Type": "MusicArtist" })));
        for b in 0..4 {
            let album = format!("album{a}{b}");
            let album_name = title(a * 40 + b * 13 + 5);
            let mut item = common(&album, &album_name, a * 4 + b);
            item["People"] = json!([]);
            item["OfficialRating"] = Value::Null;
            let songs = 9 + b;
            all.push(with(item, json!({
                "Type": "MusicAlbum", "AlbumArtist": name, "AlbumArtists": artists, "Artists": [name], "ChildCount": songs,
                "RunTimeTicks": songs as i64 * 215 * TICKS, "BackdropImageTags": [],
            })));
            for n in 1..=songs {
                let id = format!("{album}song{n:02}");
                let guest = if n % 5 == 4 { json!([name, "Elio Marchetti"]) } else { json!([name]) };
                all.push(json!({
                    "Id": id, "Name": title(a * 61 + b * 17 + n * 3), "SortName": title(a * 61 + b * 17 + n * 3).to_lowercase(),
                    "Type": "Audio", "Album": album_name, "AlbumId": album, "AlbumPrimaryImageTag": "t1",
                    "AlbumArtist": name, "AlbumArtists": artists, "Artists": guest, "ImageTags": {},
                    "IndexNumber": (n - 1) % 8 + 1, "ParentIndexNumber": (n - 1) / 8 + 1, "ProductionYear": 2026 - ((a * 4 + b) * 5 % 40),
                    "Genres": [GENRES[(a * 4 + b) % 8]], "RunTimeTicks": (150 + n as i64 * 37 % 130) * TICKS, "HasLyrics": a < 2,
                    "DateCreated": "2026-03-01T12:00:00.0000000Z",
                    "MediaSources": [{
                        "Id": id, "Name": "Original", "Container": "flac", "Bitrate": 900_000, "SupportsDirectPlay": true,
                        "SupportsTranscoding": true,
                        "MediaStreams": [{ "Type": "Audio", "Index": 0, "Codec": "flac", "Channels": 2, "DisplayTitle": "FLAC - Stereo" }],
                    }],
                }));
            }
        }
    }
    // The first two are neighbours in no list, and one holds a series as well.
    let films = |n: &[usize]| n.iter().filter(|n| **n < movies).map(|n| format!("movie{n:05}")).collect::<Vec<_>>();
    let mixed = films(&[31, 4, 12]).into_iter().chain(["series002".to_owned()]).collect();
    for (n, (name, contains)) in
        [("The Lighthouse Collection", mixed), ("Long Winters", films(&[7, 57, 107, 157])), ("Unsorted", vec![])]
            .into_iter()
            .enumerate()
    {
        let mut item = common(&format!("collection{n}"), name, n + 11);
        item["People"] = json!([]);
        all.push(with(item, json!({ "Type": "BoxSet", "ChildCount": contains.len(), "Contains": contains })));
    }
    for (c, name) in [
        "Harbour One",
        "Harbour Two",
        "Coast News",
        "Lighthouse",
        "Kids' Bay",
        "Sport Nord",
        "Film Four Winds",
        "Archive",
        "Local 9",
        "Music Box",
        "Culture",
        "Test Card",
    ]
    .iter()
    .enumerate()
    {
        let id = format!("channel{c:02}");
        let mut source = sources(&id)[0].clone();
        source["Name"] = json!("Aerial");
        source["Bitrate"] = json!(8_000_000);
        all.push(json!({
            "Id": id, "Name": name, "Type": "TvChannel", "ChannelNumber": (c + 1).to_string(), "ImageTags": { "Primary": "t1" },
            "MediaSources": [source],
        }));
    }
    for (n, name) in ["The Long Winter", "Night Ferry", "Championship Rowing"].iter().enumerate() {
        let id = format!("recording{n}");
        let extra = json!({
            "Type": "Video", "IsRecording": true, "MediaSources": sources(&id), "RunTimeTicks": (28 + n as i64 * 31) * 60 * TICKS,
            "OwnerId": "live", "People": [],
        });
        all.push(with(common(&id, name, n + 21), extra));
    }
    for (n, name) in ["Summer on the Coast", "The Old Harbour", "Winter Light"].iter().enumerate() {
        all.push(json!({
            "Id": format!("photoalbum{n}"), "Name": name, "SortName": name.to_lowercase(), "Type": "PhotoAlbum",
            "ImageTags": { "Primary": "t1" }, "ChildCount": 16, "DateCreated": "2026-06-01T12:00:00.0000000Z",
        }));
    }
    for n in 0..48 {
        all.push(json!({
            "Id": format!("photo{n:04}"), "Name": format!("IMG_{:04}", 2210 + n * 3), "SortName": format!("img_{:04}", 2210 + n * 3),
            "Type": "Photo", "ParentId": format!("photoalbum{}", n / 16), "ImageTags": { "Primary": "t1" },
            "Width": if n % 4 == 2 { 4000 } else { 6000 }, "Height": if n % 4 == 2 { 6000 } else { 4000 },
            "PremiereDate": format!("2025-{:02}-{:02}T{:02}:15:00.0000000Z", 6 + n / 16, 1 + n % 28, 7 + n % 14),
            "ProductionYear": 2025, "CameraMake": "NIKON CORPORATION", "CameraModel": "NIKON D750", "ExposureTime": 0.004,
            "Aperture": 2.8, "IsoSpeedRating": 200, "FocalLength": 35.0, "DateCreated": "2026-06-01T12:00:00.0000000Z",
            "Genres": if n % 3 == 0 { json!(["Sea"]) } else { json!([]) },
        }));
    }
    let clip = common("clip0", "Evening Ferry", 3);
    all.push(with(clip, json!({
        "Type": "Video", "ParentId": "photoalbum0", "MediaSources": sources("clip0"), "RunTimeTicks": 95 * TICKS, "People": [],
    })));
    for (n, (name, end, pages)) in [
        ("The Keeper's Log", "epub", 0),
        ("Harbour Tales 1", "cbz", 24),
        ("Tide Tables", "pdf", 3),
        ("A Map of Nowhere", "mobi", 0),
        ("Letters from the Ice", "epub", 0),
        ("Harbour Tales 2", "cbz", 24),
        ("Salt", "epub", 0),
        ("The Second Lamp", "epub", 0),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("book{n}");
        let mut item = common(&id, name, n + 7);
        item["People"] =
            json!([{ "Id": "person2", "Name": "Ines Valcourt", "Type": "Author", "PrimaryImageTag": "p" }]);
        item["OfficialRating"] = Value::Null;
        item["BackdropImageTags"] = json!([]);
        let extra = json!({ "Type": "Book", "Path": format!("/books/{name}.{end}"), "PageCount": pages });
        all.push(with(item, extra));
    }
    for (n, name) in ["The Keeper's Log, read aloud", "Salt, read aloud"].iter().enumerate() {
        let id = format!("audiobook{n}");
        let mut item = common(&id, name, n + 2);
        item["People"] = json!([]);
        item["OfficialRating"] = Value::Null;
        item["BackdropImageTags"] = json!([]);
        all.push(with(item, json!({
            "Type": "AudioBook", "RunTimeTicks": (5 + n as i64) * 3600 * TICKS, "AlbumArtist": "Ines Valcourt", "Artists": ["Ines Valcourt"],
            "MediaSources": [{
                "Id": id, "Name": "Original", "Container": "m4b", "Bitrate": 128_000, "SupportsDirectPlay": true,
                "SupportsTranscoding": true,
                "MediaStreams": [{ "Type": "Audio", "Index": 0, "Codec": "aac", "Channels": 2, "DisplayTitle": "AAC - Stereo" }],
            }],
        })));
    }
    for p in &people {
        all.push(json!({
            "Id": p["Id"], "Name": p["Name"], "Type": "Person", "ImageTags": { "Primary": "p" }, "Overview": PLOT,
        }));
    }
    all
}
