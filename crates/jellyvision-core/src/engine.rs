use crate::art::Queue;
use crate::books::{BookError, Leaf, Place, Sheet, Shelf};
use crate::manage::{self, Deed, Seen, Topic};
use crate::relay::{Address, Relay};
use crate::{Account, Config, Dirs, Quality, SecretStore};
use bytes::Bytes;
use jellyvision_api::{
    ApiError, Ask, AuthResult, Client, Device, Group, GroupNews, GroupOrder, GroupQueue, ImageRef, Item, ItemKind,
    LyricLine, MediaSegment, MediaSource, MediaStream, News, Order, PlayHow, PlayMethod, PlaybackReport, Repeating,
    Socket, Streams, Timer, Url, User, UserData, moment, normalize_server_url, seconds_to_ticks, stamp,
};
use jellyvision_books::Book;
use jellyvision_cache::{Artwork, CacheError, Card, Facets, PendingMark, Store, View, sync};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;
use tokio::sync::{Notify, mpsc::UnboundedReceiver, mpsc::UnboundedSender, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

/// Pictures downloaded at once. More only makes each one slower.
const DOWNLOADS: usize = 6;
const ROW: usize = 24;
/// Songs to play in one go: a day or two of them.
const GATHER: usize = 1000;
const MIX: usize = 200;
/// Channels of a guide. Some people have thousands, and look at the first few.
const CHANNELS: usize = 1500;
const RECORDINGS: usize = 300;
/// Episodes a group goes on with.
const TOGETHER: usize = 100;
/// How often clocks are compared while watching together.
const CLOCKS: Duration = Duration::from_secs(30);
/// What a search looks for, besides those with a search of their own.
const KINDS: &str = "Movie,Series,BoxSet,Video,MusicVideo,MusicAlbum,Playlist,Photo,PhotoAlbum,Book,AudioBook";
/// How long typing has to rest before the server is asked to search too.
const PAUSE: Duration = Duration::from_millis(250);
/// How often a library is checked for changes while the app stays open.
const RESYNC: Duration = Duration::from_secs(15 * 60);

/// What the UI asks for. Asking for another page of the same sort cancels the one before it.
#[derive(Clone, Debug)]
pub enum Command {
    /// Finds the server and offers a Quick Connect code for it.
    Connect(String),
    SignIn {
        name: String,
        password: Password,
    },
    CancelSignIn,
    SignOut,
    /// Goes on as somebody else who has signed in here before. Nobody is signed out.
    SwitchTo(Account),
    /// Back to the sign-in page, for another account. Nobody is signed out.
    Leave,
    /// Signs an account out that isn't the one in use.
    Forget(Account),
    Home,
    Library {
        id: String,
        view: View,
    },
    Detail(String),
    Search(String),
    Art {
        image: ImageRef,
        ahead: bool,
    },
    SetFavorite(String, bool),
    SetPlayed(String, bool),
    /// Works out how to play an item. `transcode` is the way out when the original won't play.
    Play {
        item: String,
        quality: Quality,
        from_start: bool,
        transcode: bool,
        want: Want,
    },
    /// Asks for [`Event::Gathered`].
    Gather(Gather),
    /// Gets a book to read. Asks for [`Event::Book`].
    Read(String),
    /// Asks for [`Event::Leaf`]. The first string is the book's id.
    Leaf(String, Arc<Book>, Leaf),
    /// How far somebody has come in a book.
    KeepPlace(Place),
    /// Asks for [`Event::Lyrics`] of a song.
    Lyrics(String),
    /// Asks for [`Event::Groups`].
    Groups,
    /// For the group this device is in, or to get into one. Done in the order they were asked for.
    Together(Ask),
    /// Has the group play something. `on` has an episode followed by those after it.
    PlayTogether {
        items: Vec<Item>,
        at: usize,
        start: f64,
        on: bool,
    },
    /// Asks for [`Event::Devices`].
    Devices,
    /// Tells another device what to do.
    Steer {
        session: String,
        what: Steer,
    },
    /// Asks for [`Event::Guide`], for a span between two times.
    Guide {
        from: i64,
        to: i64,
    },
    /// Asks for [`Event::Recordings`].
    Recordings,
    /// Asks for [`Event::Schedule`].
    Schedule,
    Record(Record),
    /// Asks for [`Event::Playlists`].
    Playlists,
    AddToPlaylist {
        playlist: AddTo,
        items: Vec<String>,
    },
    /// Edits are made in the order they were asked for.
    EditPlaylist {
        id: String,
        edit: PlaylistEdit,
    },
    Report(Tick),
    /// Another version of the same video took over from this one, which the server can drop.
    Replaced(Arc<Playback>),
    /// Asks for [`Event::Looked`]. Only for administrators.
    Look(Topic),
    /// Asks for [`Event::Done`]. Only for administrators.
    Do(Box<Deed>),
    /// Tries the server again now instead of at the next retry.
    Refresh,
    SaveConfig(Box<Config>),
    /// Drops the sender once the settings and playback reports sent before this are through.
    Flush(mpsc::Sender<()>),
}

/// Songs to play that no page has at hand. Each names an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gather {
    /// Everything by an artist.
    By(String),
    /// Songs that go well with it.
    Mix(String),
}

/// A point in time that somebody else named, as far from now as this device can tell.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    said: std::time::Instant,
    ahead: f64,
}

impl Moment {
    pub fn now() -> Self {
        Self { said: std::time::Instant::now(), ahead: 0.0 }
    }

    /// Seconds until then; negative once it has passed.
    pub fn left(&self) -> f64 {
        self.ahead - self.said.elapsed().as_secs_f64()
    }
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |t| t.as_millis() as i64)
}

/// What goes to the group, one after the other.
enum Joint {
    Ask(Ask),
    Play { items: Vec<Item>, at: usize, start: f64, on: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Steer {
    /// Something, from a place in it in seconds.
    Play(String, f64),
    PlayPause,
    Stop,
    Next,
    Previous,
    /// From 0 to 100.
    Volume(i32),
}

/// Changes to what gets recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// A programme.
    Once(String),
    /// Every programme of the series this one is from.
    Series(String),
    /// A [`Timer`] for one programme.
    Cancel(String),
    CancelSeries(String),
}

/// What is on between two times, in seconds since 1970.
#[derive(Clone, Debug, Default)]
pub struct Guide {
    pub from: i64,
    pub to: i64,
    pub channels: Arc<[Channel]>,
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
    pub item: Item,
    /// One after the other. There may be gaps, and none at all without a guide on the server.
    pub shows: Vec<Show>,
}

#[derive(Clone, Debug, Default)]
pub struct Show {
    pub item: Item,
    pub start: i64,
    pub end: i64,
}

impl Channel {
    pub fn on_at(&self, time: i64) -> Option<&Show> {
        self.shows.iter().find(|s| s.start <= time && time < s.end)
    }
}

/// Where to add something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddTo {
    /// A new playlist of this name.
    New(String),
    Known {
        id: String,
        name: String,
    },
}

/// Both name an item by its [`Item::playlist_item_id`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistEdit {
    Remove(String),
    Move { entry: String, to: usize },
}

/// Never shows up in a log.
#[derive(Clone)]
pub struct Password(pub String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(..)")
    }
}

/// What to hear and read. A player with the whole file in hand finds it there by itself; a
/// converted video only has what was asked for.
#[derive(Clone, Debug, Default)]
pub struct Want {
    /// Best first, as ISO 639 codes. None leaves it to the server and the file.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub show_subtitles: bool,
    /// Picked while watching, by the stream's number in the file. Goes before the languages.
    pub audio: Option<i32>,
    /// `Some(None)` when they were turned off.
    pub subtitle: Option<Option<i32>>,
    /// Which of the item's versions, by its [`MediaSource::id`]. None takes the first that plays
    /// as it is.
    pub source: Option<String>,
}

/// Where playback is, for the server's sake.
#[derive(Clone, Debug)]
pub struct Tick {
    pub playback: Arc<Playback>,
    pub kind: TickKind,
    pub time: f64,
    pub paused: bool,
    pub muted: bool,
    /// From 0 to 100.
    pub volume: f64,
    /// Streams of the original.
    pub audio: Option<i32>,
    pub subtitle: Option<i32>,
    pub repeat: Repeating,
    pub shuffled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickKind {
    Start,
    Progress,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Online,
    /// The server can't be reached; what is shown comes from this computer.
    Offline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInError {
    BadAddress,
    Unreachable,
    WrongPassword,
    /// The token the server gave couldn't be stored safely.
    NotSaved(String),
    Other(ApiError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeRowKind {
    Resume,
    /// Books to go on with, read out and to read.
    Listening,
    Reading,
    NextUp,
    Latest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HomeRow {
    pub kind: HomeRowKind,
    /// Empty for the rows that aren't about one library.
    pub library: String,
    pub library_name: String,
    pub items: Arc<[Item]>,
}

impl HomeRow {
    /// What the row is known by, whatever is in it.
    pub fn id(&self) -> String {
        match self.kind {
            HomeRowKind::Resume => "resume".into(),
            HomeRowKind::Listening => "listening".into(),
            HomeRowKind::Reading => "reading".into(),
            HomeRowKind::NextUp => "next".into(),
            HomeRowKind::Latest => format!("latest-{}", self.library),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub item: Item,
    pub seasons: Vec<Item>,
    pub episodes: Vec<Item>,
    pub similar: Vec<Item>,
    /// Trailers and bonus features on the server.
    pub extras: Vec<Item>,
    /// What is in a collection, or what a person had a part in. `None` until that is known.
    pub titles: Option<Vec<Item>>,
}

/// A subtitle file beside the video.
#[derive(Clone)]
pub struct Subtitle {
    /// Its number among the streams of the original file.
    pub stream: i32,
    /// On this computer: see `relay`.
    pub url: String,
    pub title: String,
    pub language: String,
    /// Shows from the start.
    pub selected: bool,
}

/// A stream only the server can put into the video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub stream: i32,
    pub title: String,
    pub selected: bool,
}

/// What the server makes of a video that can't be sent as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conversion {
    pub video: Option<String>,
    pub audio: Option<String>,
    /// Bits a second it aims for.
    pub bitrate: Option<i64>,
    /// In the server's words, such as `ContainerBitrateExceedsLimit`.
    pub reasons: Vec<String>,
}

/// Its plans are in the address it gives for the outcome.
fn conversion(url: &Url) -> Conversion {
    let mut out = Conversion::default();
    let mut bits = [None; 2];
    for (name, value) in url.query_pairs() {
        let first = || value.split(',').next().filter(|v| !v.is_empty()).map(str::to_owned);
        match name.to_ascii_lowercase().as_str() {
            "videocodec" => out.video = first(),
            "audiocodec" => out.audio = first(),
            "videobitrate" => bits[0] = value.parse::<i64>().ok(),
            "audiobitrate" => bits[1] = value.parse::<i64>().ok(),
            "transcodereasons" => {
                out.reasons = value.split(',').map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned).collect();
            }
            _ => {}
        }
    }
    out.bitrate = bits[0].map(|b| b + bits[1].unwrap_or(0));
    out
}

/// Everything a player needs to start.
#[derive(Clone)]
pub struct Playback {
    pub item: Item,
    /// On this computer: see `relay`.
    pub url: String,
    pub start: f64,
    /// Subtitles that aren't inside the video.
    pub subtitles: Vec<Subtitle>,
    /// The sound tracks of the original, while the server converts it: the video itself has one.
    pub audio: Vec<Offer>,
    /// Subtitles made of pictures, which a converted video can only have drawn into it.
    pub drawn: Vec<Offer>,
    pub segments: Vec<MediaSegment>,
    pub method: PlayMethod,
    /// Set while the server converts it.
    pub conversion: Option<Conversion>,
    /// The episode after this one.
    pub next: Option<Item>,
    /// Which of the item's versions this is.
    pub source: String,
    session: Option<String>,
    /// The server's name for the channel it has tuned in to.
    live: Option<String>,
}

impl std::fmt::Debug for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playback").field("item", &self.item.name).field("method", &self.method).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    ServerFound {
        name: String,
        quick_connect: Option<String>,
        /// Who can be picked instead of typed in.
        users: Vec<User>,
    },
    SignInFailed(SignInError),
    /// Everybody who can be switched to. Comes before the two below.
    Accounts(Vec<Account>),
    SignedIn(Account),
    /// The user signed out, or the server no longer accepts the token.
    SignedOut {
        expired: bool,
        /// Who it was, or was to be.
        who: Option<Account>,
    },
    /// Whether this user runs the server.
    Administers(bool),
    Looked(Topic, Result<Seen, ApiError>),
    Done(Box<Deed>, Result<(), ApiError>),
    Libraries(Arc<[Item]>),
    Home(Vec<HomeRow>),
    Library {
        id: String,
        view: View,
        cards: Arc<[Card]>,
        facets: Arc<Facets>,
        syncing: bool,
    },
    Detail(Box<Detail>),
    DetailFailed(String),
    SearchResults {
        query: String,
        items: Vec<Item>,
        /// The server hasn't answered yet, so there may be more.
        searching: bool,
    },
    Art {
        image: ImageRef,
        bytes: Option<Bytes>,
    },
    /// The picture was never fetched; ask again if it is still wanted.
    ArtDropped(ImageRef),
    /// Watched state or favourite changed, here or on the server.
    UserData {
        id: String,
        data: UserData,
    },
    Gathered {
        what: Gather,
        items: Vec<Item>,
    },
    /// How much of a book has come so far, from 0 to 1.
    BookComing(String, f32),
    Book {
        id: String,
        answer: Result<Arc<Book>, BookError>,
    },
    /// `None` when that part of the file is damaged.
    Leaf {
        id: String,
        leaf: Leaf,
        answer: Option<Arc<Sheet>>,
    },
    /// Empty when the song has none.
    Lyrics {
        song: String,
        lines: Vec<LyricLine>,
    },
    /// The groups there are to join, or why they can't be known.
    Groups(Result<Vec<Group>, String>),
    /// Queues and orders come as the two below.
    Group(GroupNews),
    /// What each entry of the queue is, in the same order.
    GroupQueue(Vec<Item>, GroupQueue),
    GroupOrder(GroupOrder, Moment),
    /// The line to the server broke, and with it the group's.
    GroupLost,
    /// Other devices that take orders from this user.
    Devices(Vec<jellyvision_api::Session>),
    /// Another device wants something done here. Playing comes as [`Event::PlayThese`].
    Order(Order),
    PlayThese {
        items: Vec<Item>,
        at: usize,
        start: f64,
        how: PlayHow,
    },
    Guide(Guide),
    Recordings(Vec<Item>),
    /// What is going to be recorded: single programmes, and series.
    Schedule {
        timers: Vec<Timer>,
        series: Vec<Timer>,
    },
    /// The change was made. Guide and schedule are out of date now.
    Recorded(Record),
    /// The guide, the recordings or the schedule couldn't be had.
    LiveFailed(ApiError),
    Playlists(Vec<Item>),
    /// Something was added to the playlist of this name.
    AddedTo(String),
    /// The edits asked for are made, or couldn't be, and this is what the playlist holds now.
    PlaylistItems {
        id: String,
        items: Vec<Item>,
    },
    Playable(Arc<Playback>),
    PlayFailed(Trouble),
    Network(Network),
    Error(Trouble),
}

/// What went wrong. The words for it are the interface's, in whichever language it speaks.
#[derive(Clone, Debug)]
pub enum Trouble {
    /// Something on this computer that everything else needs, in the system's words.
    Here(String),
    /// The server didn't answer as it should.
    Server(ApiError),
    /// The settings couldn't be saved.
    Settings(String),
    /// Another device, controlled from here, didn't get something.
    Remote(ApiError),
    /// The account can't have anything recorded.
    MayNotRecord,
    Recording(ApiError),
    /// Nothing was added to the playlist of this name.
    Adding(String, ApiError),
    Playlist(ApiError),
    MayNotStartGroups,
    MayNotJoinGroups,
    Group(ApiError),
}

/// The UI's end. Dropping it stops everything in the background.
pub struct Engine {
    commands: UnboundedSender<Command>,
    events: mpsc::Receiver<Event>,
    /// `Option` so that dropping can hand it over without waiting for blocking work.
    runtime: Option<tokio::runtime::Runtime>,
}

impl Engine {
    /// `wake` is called from a background thread whenever an event is ready to be picked up.
    pub fn start(
        config: Config,
        dirs: Dirs,
        secrets: Arc<dyn SecretStore>,
        device_name: String,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(8)
            .thread_name("jellyvision")
            .enable_all()
            .build()?;
        let (commands, inbox) = tokio::sync::mpsc::unbounded_channel();
        let (outbox, events) = mpsc::channel();
        let out = Out { events: Mutex::new(outbox), wake: Box::new(wake), network: Mutex::new(None) };
        let device =
            Device { name: device_name, id: config.device_id.clone(), version: env!("CARGO_PKG_VERSION").into() };
        let core = Core {
            config,
            dirs,
            secrets,
            device,
            out: Arc::new(out),
            session: None,
            sign_in: None,
            connecting: None,
            approval: None,
        };
        runtime.spawn(core.run(inbox));
        Ok(Self { commands, events, runtime: Some(runtime) })
    }

    pub fn send(&self, command: Command) {
        // Only fails once the engine is gone, and with it the app.
        let _ = self.commands.send(command);
    }

    pub fn try_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// For just before the end: receiving returns once everything sent so far that must not get
    /// lost has gone through. That can take as long as the server does, so wait elsewhere.
    pub fn flush(&self) -> mpsc::Receiver<()> {
        let (done, flushed) = mpsc::channel();
        self.send(Command::Flush(done));
        flushed
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

struct Out {
    events: Mutex<mpsc::Sender<Event>>,
    wake: Box<dyn Fn() + Send + Sync>,
    network: Mutex<Option<Network>>,
}

impl Out {
    fn send(&self, event: Event) {
        let _ = self.events.lock().unwrap_or_else(PoisonError::into_inner).send(event);
        (self.wake)();
    }

    fn network(&self, now: Network) {
        let before = self.network.lock().unwrap_or_else(PoisonError::into_inner).replace(now);
        if before != Some(now) {
            self.send(Event::Network(now));
        }
    }
}

/// Replacing or dropping it cancels the work.
#[derive(Default)]
struct Slot(Option<JoinHandle<()>>);

impl Slot {
    fn run(&mut self, work: impl Future<Output = ()> + Send + 'static) {
        self.cancel();
        self.0 = Some(tokio::spawn(work));
    }

    fn cancel(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Core {
    config: Config,
    dirs: Dirs,
    secrets: Arc<dyn SecretStore>,
    device: Device,
    out: Arc<Out>,
    session: Option<Session>,
    sign_in: Option<(Client, String)>,
    connecting: Option<JoinHandle<Internal>>,
    /// Waits for Quick Connect beside `connecting`, so a mistyped password doesn't end it.
    approval: Option<JoinHandle<Internal>>,
}

/// What a background task asks the main loop to do.
enum Internal {
    Found { client: Client, name: String },
    Authenticated { client: Client, server_name: String, auth: AuthResult },
    Failed(SignInError),
}

/// Everything that belongs to one signed-in user and ends with them.
struct Session {
    shared: Arc<Shared>,
    home: Slot,
    library: Slot,
    detail: Slot,
    search: Slot,
    play: Slot,
    read: Slot,
    lyrics: Slot,
    guide: Slot,
    reports: UnboundedSender<Due>,
    edits: UnboundedSender<(String, PlaylistEdit)>,
    joint: UnboundedSender<Joint>,
    _sync: Slot,
    _art: Slot,
    _line: Slot,
    _relay: Slot,
}

/// One queue, so that a stop never overtakes the progress before it.
enum Due {
    Tick(Tick),
    Place(Place),
    Flush(mpsc::Sender<()>),
}

struct Shared {
    client: Client,
    store: Arc<Store>,
    art: Artwork,
    books: Shelf,
    relay: Address,
    out: Arc<Out>,
    wanted: Mutex<Queue>,
    art_bell: Notify,
    /// Bumped when stored library items change, for the open grid to read again.
    library_version: watch::Sender<u64>,
    syncing: watch::Sender<bool>,
    refresh: Notify,
    expired: Notify,
    /// Held from reading watched state out of the store until the interface has been told, or
    /// something read before a change could be told after it, and undo it on screen.
    telling: tokio::sync::Mutex<()>,
    /// The last comparisons with the server's clock: how long each took, and how far ahead it is.
    clock: Mutex<VecDeque<(i64, i64)>>,
    /// This device is in a group, as far as it knows.
    grouped: AtomicBool,
}

impl Core {
    async fn run(mut self, mut inbox: UnboundedReceiver<Command>) {
        self.restore().await;
        loop {
            let expired = async {
                match &self.session {
                    Some(s) => s.shared.expired.notified().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                command = inbox.recv() => match command {
                    Some(command) => self.handle(command).await,
                    None => return,
                },
                () = expired => self.end_session(true).await,
                done = finished(&mut self.connecting) => self.connected(done).await,
                done = finished(&mut self.approval) => self.connected(done).await,
            }
        }
    }

    /// Signs in with what was saved, without asking the server: cached pages show at once, and a
    /// token that no longer works is found out by the first request.
    async fn restore(&mut self) {
        // Settings from before there was a list of accounts only have the one.
        if let Some(account) = self.config.account.clone() {
            self.config.remember(account);
        }
        self.tell_accounts();
        let account = self.config.account.clone();
        match account {
            Some(account) if !self.config.ask_who || self.config.accounts.len() < 2 => self.enter(account).await,
            _ => {
                self.config.account = None;
                self.out.send(Event::SignedOut { expired: false, who: None });
            }
        }
    }

    fn tell_accounts(&self) {
        self.out.send(Event::Accounts(self.config.accounts.clone()));
    }

    async fn enter(&mut self, account: Account) {
        let (secrets, name) = (self.secrets.clone(), account.secret_name());
        let token = tokio::task::spawn_blocking(move || secrets.read(&name)).await.ok().flatten();
        let client = normalize_server_url(&account.server).and_then(|url| Client::new(url, self.device.clone()));
        match (token, client) {
            (Some(token), Ok(client)) => {
                let client = client.signed_in(&account.user_id, token);
                self.begin_session(client, account).await;
            }
            _ => {
                self.config.account = None;
                self.out.send(Event::SignedOut { expired: true, who: Some(account) });
            }
        }
    }

    /// Ends the session, and leaves the account as it is.
    fn leave(&mut self) -> Option<Account> {
        self.stop_signing_in();
        drop(self.session.take());
        self.config.account.take()
    }

    /// Takes an account's token away here, and at the server if that can be reached.
    async fn drop_token(&self, account: Account) {
        let (secrets, name) = (self.secrets.clone(), account.secret_name());
        let token = tokio::task::spawn_blocking(move || {
            let token = secrets.read(&name);
            secrets.delete(&name);
            token
        });
        let client = normalize_server_url(&account.server).and_then(|url| Client::new(url, self.device.clone()));
        if let (Ok(Some(token)), Ok(client)) = (token.await, client) {
            // Best effort: signing out has to work without the server too.
            tokio::spawn(async move { client.signed_in(&account.user_id, token).sign_out().await });
        }
    }

    async fn begin_session(&mut self, client: Client, account: Account) {
        // Ids come from the server; only their letters and digits may name a file.
        let clean = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).take(64).collect::<String>();
        let library: PathBuf =
            self.dirs.cache.join(format!("library-{}-{}.db", clean(&account.server_id), clean(&account.user_id)));
        let (art_dir, limit) = (self.dirs.cache.join("artwork"), self.config.artwork_limit_mb * 1024 * 1024);
        let books = Shelf::new(self.dirs.cache.join("books"), clean(&account.server_id));
        let opened = tokio::task::spawn_blocking(move || {
            Ok::<_, CacheError>((Store::open(&library)?, Artwork::open(art_dir, limit)?))
        });
        let (store, art) = match opened.await {
            Ok(Ok(opened)) => opened,
            Ok(Err(e)) => return self.out.send(Event::Error(Trouble::Here(e.to_string()))),
            Err(e) => return self.out.send(Event::Error(Trouble::Here(e.to_string()))),
        };
        let relay = match Relay::open().await {
            Ok(relay) => relay,
            Err(e) => return self.out.send(Event::Error(Trouble::Here(e.to_string()))),
        };
        let mut serve = Slot::default();
        let address = relay.address();
        serve.run(relay.serve(client.clone()));
        let shared = Arc::new(Shared {
            client,
            relay: address,
            store: Arc::new(store),
            art,
            books,
            out: self.out.clone(),
            wanted: Mutex::default(),
            art_bell: Notify::new(),
            library_version: watch::Sender::new(0),
            syncing: watch::Sender::new(false),
            refresh: Notify::new(),
            expired: Notify::new(),
            telling: tokio::sync::Mutex::default(),
            clock: Mutex::default(),
            grouped: AtomicBool::new(false),
        });
        let (mut sync, mut art, mut line) = (Slot::default(), Slot::default(), Slot::default());
        line.run(shared.clone().listen());
        sync.run(shared.clone().keep_in_sync());
        art.run(shared.clone().fetch_art());
        // Not in a slot: the last report still goes out while the session is taken down.
        let (reports, due) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(shared.clone().send_reports(due));
        let (edits, asked) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(shared.clone().edit_playlists(asked));
        let (joint, asked) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(shared.clone().stay_together(asked));
        self.session = Some(Session {
            shared,
            home: Slot::default(),
            library: Slot::default(),
            detail: Slot::default(),
            search: Slot::default(),
            play: Slot::default(),
            read: Slot::default(),
            lyrics: Slot::default(),
            guide: Slot::default(),
            reports,
            edits,
            joint,
            _sync: sync,
            _art: art,
            _line: line,
            _relay: serve,
        });
        self.out.send(Event::SignedIn(account));
    }

    async fn end_session(&mut self, expired: bool) {
        if self.session.is_none() {
            return;
        }
        let who = self.leave();
        if let Some(account) = who.clone() {
            if !expired {
                // Who was thrown out by the server stays on the list, to sign in again.
                self.config.accounts.retain(|a| !a.is(&account));
            }
            self.drop_token(account).await;
        }
        self.save_config().await;
        self.tell_accounts();
        self.out.send(Event::SignedOut { expired, who });
    }

    async fn save_config(&self) {
        let (config, dir) = (self.config.clone(), self.dirs.config.clone());
        if let Ok(Err(e)) = tokio::task::spawn_blocking(move || config.save(&dir)).await {
            self.out.send(Event::Error(Trouble::Settings(e.to_string())));
        }
    }

    fn stop_signing_in(&mut self) {
        self.sign_in = None;
        for task in [self.connecting.take(), self.approval.take()].into_iter().flatten() {
            task.abort();
        }
    }

    fn try_connecting(&mut self, work: impl Future<Output = Internal> + Send + 'static) {
        if let Some(old) = self.connecting.replace(tokio::spawn(work)) {
            old.abort();
        }
    }

    async fn connected(&mut self, what: Internal) {
        match what {
            Internal::Failed(e) => self.out.send(Event::SignInFailed(e)),
            Internal::Found { client, name } => {
                self.sign_in = Some((client.clone(), name.clone()));
                let (start, users) = tokio::join!(
                    async {
                        match client.quick_connect_enabled().await {
                            Ok(true) => client.quick_connect_start().await.ok(),
                            _ => None,
                        }
                    },
                    client.public_users(),
                );
                let users = users.unwrap_or_default();
                let code = start.as_ref().map(|q| q.code.clone());
                self.out.send(Event::ServerFound { name: name.clone(), quick_connect: code, users });
                if let Some(q) = start {
                    self.approval = Some(tokio::spawn(async move {
                        loop {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            match client.quick_connect_poll(&q.secret).await {
                                Ok(state) if state.authenticated => break,
                                Ok(_) => {}
                                Err(e) if e.is_transient() => {}
                                // The code ran out. The password form is still there.
                                Err(_) => std::future::pending().await,
                            }
                        }
                        match client.quick_connect_finish(&q.secret).await {
                            Ok(auth) => Internal::Authenticated { client, server_name: name, auth },
                            Err(e) => Internal::Failed(sign_in_error(e)),
                        }
                    }));
                }
            }
            Internal::Authenticated { client, server_name, auth } => {
                let account = Account {
                    server: client.server_url().to_string(),
                    server_id: auth.server_id.clone(),
                    server_name,
                    user_id: auth.user.id.clone(),
                    user_name: auth.user.name.clone(),
                    picture: auth.user.primary_image_tag.clone(),
                };
                let (secrets, name, token) = (self.secrets.clone(), account.secret_name(), auth.access_token.clone());
                let saved = tokio::task::spawn_blocking(move || secrets.write(&name, &token)).await;
                if let Ok(Err(e)) = saved {
                    return self.out.send(Event::SignInFailed(SignInError::NotSaved(e)));
                }
                self.stop_signing_in();
                self.config.account = Some(account.clone());
                self.config.remember(account.clone());
                self.save_config().await;
                self.tell_accounts();
                self.begin_session(client.signed_in(&auth.user.id, &auth.access_token), account).await;
            }
        }
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Connect(address) => {
                let client = normalize_server_url(&address).and_then(|url| Client::new(url, self.device.clone()));
                let Ok(client) = client else {
                    return self.out.send(Event::SignInFailed(SignInError::BadAddress));
                };
                self.stop_signing_in();
                self.try_connecting(async move {
                    match client.public_info().await {
                        Ok(info) => Internal::Found { client, name: info.server_name },
                        // Something answered, but not a Jellyfin server.
                        Err(ApiError::Offline) => Internal::Failed(SignInError::Unreachable),
                        Err(_) => Internal::Failed(SignInError::BadAddress),
                    }
                });
            }
            Command::SignIn { name, password } => {
                let Some((client, server_name)) = self.sign_in.clone() else { return };
                self.try_connecting(async move {
                    match client.sign_in(&name, &password.0).await {
                        Ok(auth) => Internal::Authenticated { client, server_name, auth },
                        Err(e) => Internal::Failed(sign_in_error(e)),
                    }
                });
            }
            Command::CancelSignIn => self.stop_signing_in(),
            Command::SignOut => self.end_session(false).await,
            Command::SwitchTo(account) => {
                self.leave();
                self.config.account = Some(account.clone());
                self.save_config().await;
                self.enter(account).await;
            }
            Command::Leave => {
                let who = self.leave();
                self.save_config().await;
                self.out.send(Event::SignedOut { expired: false, who });
            }
            Command::Forget(account) => {
                self.config.accounts.retain(|a| !a.is(&account));
                self.drop_token(account).await;
                self.save_config().await;
                self.tell_accounts();
            }
            // Pictures of those who can be picked, before anybody is signed in.
            Command::Art { image, .. } if self.session.is_none() => {
                let (out, client) = (self.out.clone(), self.sign_in.as_ref().map(|s| s.0.clone()));
                drop(tokio::spawn(async move {
                    let bytes = match client {
                        Some(client) => client.image(&image).await.ok(),
                        None => None,
                    };
                    out.send(Event::Art { image, bytes });
                }));
            }
            Command::SaveConfig(config) => {
                // The UI's copy may be older than a sign-in that has just finished.
                let account = self.config.account.take();
                let accounts = std::mem::take(&mut self.config.accounts);
                self.config = Config { account, accounts, device_id: self.config.device_id.clone(), ..*config };
                self.save_config().await;
            }
            command => {
                if let Some(session) = &mut self.session {
                    session.handle(command);
                }
            }
        }
    }
}

/// Waits for a task that may not be there, and clears it once it is done.
async fn finished(task: &mut Option<JoinHandle<Internal>>) -> Internal {
    loop {
        let Some(running) = task else { return std::future::pending().await };
        let done = running.await;
        *task = None;
        if let Ok(done) = done {
            return done;
        }
    }
}

fn sign_in_error(e: ApiError) -> SignInError {
    match e {
        ApiError::Unauthorized => SignInError::WrongPassword,
        ApiError::Offline => SignInError::Unreachable,
        e => SignInError::Other(e),
    }
}

impl Session {
    fn handle(&mut self, command: Command) {
        let shared = self.shared.clone();
        match command {
            Command::Home => self.home.run(async move { shared.home().await }),
            Command::Library { id, view } => {
                self.library.run(async move { shared.library(id, view).await });
            }
            Command::Detail(id) => self.detail.run(async move { shared.detail(id).await }),
            Command::Search(query) => self.search.run(async move { shared.search(query).await }),
            Command::Art { image, ahead } => {
                let dropped = shared.wanted.lock().unwrap_or_else(PoisonError::into_inner).push(image, ahead);
                if let Some(image) = dropped {
                    shared.out.send(Event::ArtDropped(image));
                }
                shared.art_bell.notify_one();
            }
            // These aren't tied to a page: leaving it must not undo a click.
            Command::SetFavorite(id, on) => {
                drop(tokio::spawn(async move { shared.mark(id, PendingMark::Favorite, on).await }))
            }
            Command::SetPlayed(id, on) => {
                drop(tokio::spawn(async move { shared.mark(id, PendingMark::Played, on).await }))
            }
            Command::Play { item, quality, from_start, transcode, want } => self.play.run(async move {
                match shared.playback(&item, quality, from_start, transcode, &want).await {
                    Ok(playback) => shared.out.send(Event::Playable(Arc::new(playback))),
                    Err(e) => {
                        shared.note(&e);
                        shared.out.send(Event::PlayFailed(match e {
                            CacheError::Api(e) => Trouble::Server(e),
                            e => Trouble::Here(e.to_string()),
                        }));
                    }
                }
            }),
            // A server that never hears of it stops by itself after a while.
            Command::Replaced(old) => {
                drop(tokio::spawn(async move {
                    if let Some(session) = old.session.as_deref().filter(|_| old.method == PlayMethod::Transcode) {
                        let _ = shared.client.stop_converting(session).await;
                    }
                    if let Some(live) = &old.live {
                        let _ = shared.client.close_live(live).await;
                    }
                }));
            }
            // Only fails if the task sending them panicked, and then there is nothing left to do.
            Command::Report(tick) => drop(self.reports.send(Due::Tick(tick))),
            Command::Flush(done) => drop(self.reports.send(Due::Flush(done))),
            Command::Gather(what) => self.play.run(async move {
                let found = match &what {
                    Gather::By(artist) => shared.client.songs_by(artist, GATHER).await,
                    Gather::Mix(id) => shared.client.mix(id, MIX).await,
                };
                if let Some(items) = shared.heard(found) {
                    shared.out.send(Event::Gathered { what, items });
                }
            }),
            Command::Read(id) => self.read.run(async move {
                let answer = shared.books.fetch(&shared.client, &id, |part| {
                    shared.out.send(Event::BookComing(id.clone(), part));
                });
                let answer = answer.await;
                if let Err(BookError::Api(e)) = &answer {
                    shared.note(&CacheError::Api(e.clone()));
                }
                shared.out.send(Event::Book { id, answer });
            }),
            // Turning pages quickly asks for many, and each one may be the last.
            Command::Leaf(id, book, leaf) => drop(tokio::spawn(async move {
                let answer = shared.books.leaf(book, leaf.clone()).await;
                shared.out.send(Event::Leaf { id, leaf, answer });
            })),
            Command::KeepPlace(place) => drop(self.reports.send(Due::Place(place))),
            Command::Lyrics(song) => self.lyrics.run(async move {
                // Most songs have none, which the server answers with "not found".
                let lines = shared.client.lyrics(&song).await.map(|l| l.lyrics).unwrap_or_default();
                shared.out.send(Event::Lyrics { song, lines });
            }),
            Command::Together(ask) => drop(self.joint.send(Joint::Ask(ask))),
            Command::PlayTogether { items, at, start, on } => {
                drop(self.joint.send(Joint::Play { items, at, start, on }));
            }
            Command::Groups => {
                drop(tokio::spawn(async move {
                    let found = shared.client.groups().await;
                    let answer = match &found {
                        Ok(_) => None,
                        Err(ApiError::Status(403)) => Some("Your account isn't allowed to watch in groups.".into()),
                        Err(e) => Some(e.to_string()),
                    };
                    let found = shared.heard(found).ok_or_else(|| answer.unwrap_or_default());
                    shared.out.send(Event::Groups(found));
                }));
            }
            Command::Devices => {
                drop(tokio::spawn(async move {
                    let found = shared.client.sessions().await;
                    if let Some(all) = shared.heard(found) {
                        shared.out.send(Event::Devices(all));
                    }
                }));
            }
            Command::Steer { session, what } => {
                drop(tokio::spawn(async move {
                    let c = &shared.client;
                    let done = match what {
                        Steer::Play(item, start) => c.play_on(&session, &[item], seconds_to_ticks(start)).await,
                        Steer::PlayPause => c.steer(&session, "PlayPause").await,
                        Steer::Stop => c.steer(&session, "Stop").await,
                        Steer::Next => c.steer(&session, "NextTrack").await,
                        Steer::Previous => c.steer(&session, "PreviousTrack").await,
                        Steer::Volume(percent) => c.set_volume_on(&session, percent).await,
                    };
                    if let Err(e) = &done {
                        shared.out.send(Event::Error(Trouble::Remote(e.clone())));
                    }
                    shared.heard(done);
                }));
            }
            Command::Guide { from, to } => self.guide.run(async move {
                let found = shared.guide(from, to).await;
                shared.tell(found.map(Event::Guide));
            }),
            Command::Recordings => {
                drop(tokio::spawn(async move {
                    let found = shared.client.recordings(RECORDINGS).await;
                    shared.tell(found.map(Event::Recordings));
                }));
            }
            Command::Schedule => {
                drop(tokio::spawn(async move {
                    let found = tokio::try_join!(shared.client.timers(false), shared.client.timers(true));
                    shared.tell(found.map(|(timers, series)| Event::Schedule { timers, series }));
                }));
            }
            Command::Record(what) => {
                drop(tokio::spawn(async move {
                    let done = match &what {
                        Record::Once(show) => shared.client.record(show, false).await,
                        Record::Series(show) => shared.client.record(show, true).await,
                        Record::Cancel(timer) => shared.client.cancel_timer(timer, false).await,
                        Record::CancelSeries(timer) => shared.client.cancel_timer(timer, true).await,
                    };
                    shared.out.send(match &done {
                        Ok(()) => Event::Recorded(what),
                        Err(ApiError::Status(403)) => Event::Error(Trouble::MayNotRecord),
                        Err(e) => Event::Error(Trouble::Recording(e.clone())),
                    });
                    shared.heard(done);
                }));
            }
            Command::Playlists => {
                drop(tokio::spawn(async move {
                    if let Some(all) = shared.heard(shared.client.playlists().await) {
                        shared.out.send(Event::Playlists(all));
                    }
                }));
            }
            Command::AddToPlaylist { playlist, items } => {
                drop(tokio::spawn(async move { shared.add_to_playlist(playlist, items).await }));
            }
            Command::EditPlaylist { id, edit } => drop(self.edits.send((id, edit))),
            Command::Look(topic) => {
                drop(tokio::spawn(async move {
                    let seen = manage::look(&shared.client, &topic).await;
                    if let Err(e) = &seen {
                        shared.note(&e.clone().into());
                    }
                    shared.out.send(Event::Looked(topic, seen));
                }));
            }
            Command::Do(deed) => {
                drop(tokio::spawn(async move {
                    let done = manage::act(&shared.client, &deed).await;
                    match &done {
                        Ok(()) if deed.moves_titles() => shared.refresh.notify_one(),
                        Ok(()) => {}
                        Err(e) => shared.note(&e.clone().into()),
                    }
                    shared.out.send(Event::Done(deed, done));
                }));
            }
            Command::Refresh => shared.refresh.notify_one(),
            Command::Connect(_)
            | Command::SignIn { .. }
            | Command::CancelSignIn
            | Command::SignOut
            | Command::SwitchTo(_)
            | Command::Leave
            | Command::Forget(_)
            | Command::SaveConfig(_) => {}
        }
    }
}

impl Shared {
    /// Learns from a failure whether the server is away or has thrown us out.
    fn note(&self, e: &CacheError) {
        match e {
            CacheError::Api(ApiError::Unauthorized) => self.expired.notify_one(),
            CacheError::Api(e) if e.is_transient() => self.out.network(Network::Offline),
            _ => {}
        }
    }

    /// The answer to a request, with the connection state brought up to date either way.
    fn heard<T>(&self, answer: Result<T, ApiError>) -> Option<T> {
        match answer {
            Ok(value) => {
                self.out.network(Network::Online);
                Some(value)
            }
            Err(e) => {
                self.note(&e.into());
                None
            }
        }
    }

    async fn db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> Result<T, CacheError> + Send + 'static,
    ) -> Option<T> {
        match sync::blocking(&self.store, f).await {
            Ok(value) => Some(value),
            Err(e) => {
                self.out.send(Event::Error(Trouble::Here(e.to_string())));
                None
            }
        }
    }

    async fn list(&self, name: impl Into<String>) -> Option<Vec<Item>> {
        let name = name.into();
        self.db(move |s| s.list(&name)).await.flatten()
    }

    async fn put_list(&self, name: impl Into<String>, items: Vec<Item>) {
        let name = name.into();
        self.db(move |s| s.put_list(&name, &items)).await;
    }

    // ---- Pages: cached first, then the server's word ----

    async fn home(&self) {
        let order = self.telling.lock().await;
        let cached = self.home_from_cache().await;
        if !cached.is_empty() {
            self.out.send(Event::Home(cached.clone()));
        }
        drop(order);
        let (views, resume, next) =
            tokio::join!(self.client.views(), self.client.resume("Video", ROW), self.client.next_up(ROW));
        if let Some(items) = self.heard(resume) {
            self.put_list("resume", items).await;
        }
        if let Some(items) = self.heard(next) {
            self.put_list("next-up", items).await;
        }
        if let Some(views) = self.heard(views) {
            // Most servers have no books, and needn't be asked how far somebody is in them.
            if views.iter().any(|v| matches!(v.collection_type.as_deref(), Some("books") | None)) {
                let (heard, read) = tokio::join!(self.client.resume("Audio", ROW), self.client.resume("Book", ROW));
                for (list, items) in [("listening", heard), ("reading", read)] {
                    if let Some(mut items) = self.heard(items) {
                        items.retain(|i| matches!(i.kind, ItemKind::AudioBook | ItemKind::Book));
                        self.put_list(list, items).await;
                    }
                }
            }
            let mut latest = JoinSet::new();
            for id in views.iter().filter(|v| shows_latest(v)).map(|v| v.id.clone()) {
                let client = self.client.clone();
                latest.spawn(async move { (client.latest(&id, ROW).await, id) });
            }
            self.put_list("views", views.clone()).await;
            self.out.send(Event::Libraries(views.into()));
            while let Some(done) = latest.join_next().await {
                if let Ok((Ok(items), id)) = done {
                    self.put_list(format!("latest/{id}"), items).await;
                }
            }
        }
        let _order = self.telling.lock().await;
        let fresh = self.home_from_cache().await;
        if fresh != cached || cached.is_empty() {
            self.out.send(Event::Home(fresh));
        }
    }

    async fn home_from_cache(&self) -> Vec<HomeRow> {
        let mut rows = Vec::new();
        let ours = [
            (HomeRowKind::Resume, "resume"),
            (HomeRowKind::NextUp, "next-up"),
            (HomeRowKind::Listening, "listening"),
            (HomeRowKind::Reading, "reading"),
        ];
        for (kind, name) in ours {
            let items = self.list(name).await.unwrap_or_default();
            rows.push(HomeRow { kind, library: String::new(), library_name: String::new(), items: items.into() });
        }
        let views = self.list("views").await.unwrap_or_default();
        if !views.is_empty() {
            self.out.send(Event::Libraries(views.clone().into()));
        }
        for view in views.into_iter().filter(shows_latest) {
            let items = self.list(format!("latest/{}", view.id)).await.unwrap_or_default();
            rows.push(HomeRow {
                kind: HomeRowKind::Latest,
                library: view.id,
                library_name: view.name,
                items: items.into(),
            });
        }
        rows.retain(|r| !r.items.is_empty());
        rows
    }

    /// Stays with the page for as long as it is open, sending it again as the sync fills it in.
    async fn library(&self, id: String, view: View) {
        let (mut version, mut syncing) = (self.library_version.subscribe(), self.syncing.subscribe());
        let mut last: Option<(Arc<[Card]>, bool)> = None;
        let mut facets: Option<Arc<Facets>> = None;
        loop {
            version.borrow_and_update();
            let busy = *syncing.borrow_and_update();
            let (library, wanted) = (id.clone(), view.clone());
            let Some(cards) = self.db(move |s| s.cards(&library, &wanted)).await else { return };
            let cards: Arc<[Card]> = cards.into();
            if last.as_ref().is_none_or(|(c, b)| *c != cards || *b != busy) {
                // They change with the library, but it is no matter if that shows a little late.
                if facets.is_none() || !busy {
                    let library = id.clone();
                    facets = self.db(move |s| s.facets(&library)).await.map(Arc::new).or(facets);
                }
                let facets = facets.clone().unwrap_or_default();
                last = Some((cards.clone(), busy));
                self.out.send(Event::Library { id: id.clone(), view: view.clone(), cards, facets, syncing: busy });
            }
            // A first sync stores a page several times a second; redrawing the grid needn't keep up.
            tokio::time::sleep(Duration::from_millis(400)).await;
            let changed = tokio::select! {
                c = version.changed() => c,
                c = syncing.changed() => c,
            };
            if changed.is_err() {
                return;
            }
        }
    }

    async fn detail(&self, id: String) {
        let order = self.telling.lock().await;
        let cached = self.detail_from_cache(&id).await;
        if let Some(detail) = &cached {
            self.out.send(Event::Detail(Box::new(detail.clone())));
        }
        drop(order);
        let item = match self.client.item(&id).await {
            Ok(item) => item,
            Err(e) => {
                let e = e.into();
                self.note(&e);
                if cached.is_none() {
                    self.out.send(Event::DetailFailed(id));
                }
                return;
            }
        };
        self.out.network(Network::Online);
        let (series, kind) = (series_of(&item), item.kind);
        self.db(move |s| s.put(&[item], None)).await;
        let similar = async {
            match kind {
                ItemKind::Person | ItemKind::Playlist | ItemKind::Photo | ItemKind::PhotoAlbum => None,
                _ => Some(self.client.similar(&id, 16).await),
            }
        };
        let titles = async {
            match kind {
                ItemKind::BoxSet => Some(self.client.collection(&id).await),
                ItemKind::Person => Some(self.client.titles_with(&id).await),
                ItemKind::Playlist => Some(self.client.playlist(&id).await),
                ItemKind::MusicAlbum => Some(self.client.songs_of(&id).await),
                ItemKind::MusicArtist => Some(self.client.albums_by(&id).await),
                ItemKind::PhotoAlbum => Some(self.client.photos_in(&id).await),
                _ => None,
            }
        };
        let extras = async {
            match kind {
                ItemKind::Movie | ItemKind::Series | ItemKind::Season | ItemKind::Episode => {
                    Some(self.client.extras(&id).await)
                }
                _ => None,
            }
        };
        let (similar, titles, extras, children) = tokio::join!(similar, titles, extras, async {
            match &series {
                Some(s) => Some(tokio::join!(self.client.seasons(s), self.client.episodes(s))),
                None => None,
            }
        });
        // The store has the items, but not the places in one playlist that edits go by.
        let places: Option<Vec<_>> = match &titles {
            Some(Ok(all)) if kind == ItemKind::Playlist => {
                Some(all.iter().map(|i| i.playlist_item_id.clone()).collect())
            }
            _ => None,
        };
        for (list, items) in [("similar", similar), ("titles", titles), ("extras", extras)] {
            if let Some(items) = items.and_then(|i| self.heard(i)) {
                self.put_list(format!("{list}/{id}"), items).await;
            }
        }
        if let (Some(series), Some((seasons, episodes))) = (series, children) {
            for (kind, items) in [(ItemKind::Season, seasons), (ItemKind::Episode, episodes)] {
                let Some(items) = self.heard(items) else { continue };
                let series = series.clone();
                self.db(move |s| {
                    s.put(&items, None)?;
                    s.retain_children(&series, kind, &items)
                })
                .await;
            }
        }
        let _order = self.telling.lock().await;
        let mut fresh = self.detail_from_cache(&id).await;
        let titles = fresh.as_mut().and_then(|d| d.titles.as_mut());
        if let (Some(titles), Some(places)) = (titles, places)
            && titles.len() == places.len()
        {
            titles.iter_mut().zip(places).for_each(|(item, place)| item.playlist_item_id = place);
        }
        if let Some(detail) = fresh.filter(|f| cached.as_ref() != Some(f)) {
            self.out.send(Event::Detail(Box::new(detail)));
        }
    }

    async fn detail_from_cache(&self, id: &str) -> Option<Detail> {
        let id = id.to_owned();
        self.db(move |s| {
            let Some(item) = s.item(&id)? else { return Ok(None) };
            let series = series_of(&item);
            let children = |kind| series.as_deref().map_or(Ok(Vec::new()), |series| s.children(series, kind));
            Ok(Some(Detail {
                seasons: children(ItemKind::Season)?,
                episodes: children(ItemKind::Episode)?,
                similar: s.list(&format!("similar/{id}"))?.unwrap_or_default(),
                titles: s.list(&format!("titles/{id}"))?,
                extras: s.list(&format!("extras/{id}"))?.unwrap_or_default(),
                item,
            }))
        })
        .await
        .flatten()
    }

    /// What is stored here shows at once. The server then adds what isn't: people, and the
    /// episodes of series nobody has opened yet.
    async fn search(&self, query: String) {
        let text = query.clone();
        let mut items = self.db(move |s| s.search(&text, 120)).await.unwrap_or_default();
        self.out.send(Event::SearchResults { query: query.clone(), items: items.clone(), searching: true });
        // The next letter cancels this, so the server only hears of pauses.
        tokio::time::sleep(PAUSE).await;
        let (titles, songs, episodes, artists, people) = tokio::join!(
            self.client.search(&query, KINDS, 60),
            self.client.search(&query, "Audio", 40),
            self.client.search(&query, "Episode", 40),
            self.client.search_artists(&query, 20),
            self.client.search_people(&query, 20),
        );
        // Added at the end, so nothing moves from under the user's finger.
        let mut known: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
        for found in [titles, songs, episodes, artists, people] {
            items.extend(self.heard(found).into_iter().flatten().filter(|i| known.insert(i.id.clone())));
        }
        self.out.send(Event::SearchResults { query, items, searching: false });
    }

    // ---- Playlists ----

    async fn add_to_playlist(&self, playlist: AddTo, items: Vec<String>) {
        let (answer, name) = match playlist {
            AddTo::New(name) => (self.client.create_playlist(&name, &items).await, name),
            AddTo::Known { id, name } => (self.client.add_to_playlist(&id, &items).await, name),
        };
        if let Err(e) = &answer {
            self.out.send(Event::Error(Trouble::Adding(name.clone(), e.clone())));
        }
        if self.heard(answer).is_some() {
            self.out.send(Event::AddedTo(name));
            // The first playlist brings a library of its own with it.
            self.refresh.notify_one();
        }
    }

    async fn edit_playlists(self: Arc<Self>, mut asked: UnboundedReceiver<(String, PlaylistEdit)>) {
        while let Some((id, edit)) = asked.recv().await {
            let answer = match &edit {
                PlaylistEdit::Remove(entry) => self.client.remove_from_playlist(&id, entry).await,
                PlaylistEdit::Move { entry, to } => self.client.move_in_playlist(&id, entry, *to).await,
            };
            if let Err(e) = &answer {
                self.out.send(Event::Error(Trouble::Playlist(e.clone())));
            }
            self.heard(answer);
            // The interface is ahead of this until the last edit is through.
            if asked.is_empty()
                && let Some(items) = self.heard(self.client.playlist(&id).await)
                && asked.is_empty()
            {
                self.put_list(format!("titles/{id}"), items.clone()).await;
                self.out.send(Event::PlaylistItems { id, items });
            }
        }
    }

    // ---- Marks ----

    /// Shows the change at once and tells the server when it can hear it.
    async fn mark(&self, id: String, mark: PendingMark, on: bool) {
        let item = id.clone();
        let order = self.telling.lock().await;
        let changed = self
            .db(move |s| {
                s.queue_mark(&item, mark, on)?;
                s.update_user_data(&item, |d| match mark {
                    PendingMark::Favorite => d.is_favorite = on,
                    PendingMark::Played => {
                        d.played = on;
                        d.playback_position_ticks = 0;
                        d.played_percentage = None;
                        if on {
                            d.unplayed_item_count = d.unplayed_item_count.map(|_| 0);
                        }
                    }
                })
            })
            .await
            .flatten();
        if let Some(item) = changed {
            self.out.send(Event::UserData { id, data: item.user_data });
            self.library_version.send_modify(|v| *v += 1);
        }
        drop(order);
        self.send_marks().await;
    }

    async fn send_marks(&self) {
        for (id, mark, on) in self.db(|s| s.queued_marks()).await.unwrap_or_default() {
            let answer = match mark {
                PendingMark::Favorite => self.client.set_favorite(&id, on).await,
                PendingMark::Played => self.client.set_played(&id, on).await,
            };
            let data = match answer {
                Ok(data) => Some(data),
                Err(e) if e.is_transient() || matches!(e, ApiError::Unauthorized) => return self.note(&e.into()),
                // The server has made up its mind, say because the item is gone: don't ask forever.
                Err(_) => None,
            };
            self.out.network(Network::Online);
            let item = id.clone();
            self.db(move |s| {
                s.unqueue_mark(&item, mark, on)?;
                match data {
                    Some(data) => s.update_user_data(&item, |d| *d = data).map(drop),
                    None => Ok(()),
                }
            })
            .await;
        }
    }

    // ---- Live television ----

    /// Passes on an answer, or why there is none.
    fn tell(&self, answer: Result<Event, ApiError>) {
        let event = match &answer {
            Ok(_) => None,
            Err(e) => Some(Event::LiveFailed(e.clone())),
        };
        self.out.send(self.heard(answer).or(event).expect("one of the two is there"));
    }

    async fn guide(&self, from: i64, to: i64) -> Result<Guide, ApiError> {
        let (start, end) = (stamp(from), stamp(to));
        let (channels, shows) = tokio::try_join!(self.client.channels(CHANNELS), self.client.programmes(&start, &end))?;
        let mut on: HashMap<String, Vec<Show>> = HashMap::new();
        for item in shows {
            let times = item.start_date.as_deref().and_then(moment).zip(item.end_date.as_deref().and_then(moment));
            let (Some((start, end)), Some(channel)) = (times, item.channel_id.clone()) else { continue };
            if start < end {
                on.entry(channel).or_default().push(Show { item, start, end });
            }
        }
        let channels = channels.into_iter().map(|item| {
            let mut shows = on.remove(&item.id).unwrap_or_default();
            shows.sort_by_key(|s| s.start);
            Channel { item, shows }
        });
        Ok(Guide { from, to, channels: channels.collect() })
    }

    // ---- Playback ----

    async fn playback(
        &self,
        id: &str,
        quality: Quality,
        from_start: bool,
        transcode: bool,
        want: &Want,
    ) -> Result<Playback, CacheError> {
        let (item, info, segments) = tokio::join!(
            self.client.item(id),
            self.client.playback_info(id, quality.max_bitrate(), !transcode, None),
            // Only there from Jellyfin 10.10 on, and only a convenience.
            self.client.segments(id),
        );
        let (item, mut info) = (item?, info?);
        self.out.network(Network::Online);
        let mut source = info
            .media_sources
            .iter()
            .find(|s| want.source.as_ref() == Some(&s.id))
            .or(info.media_sources.iter().find(|s| s.supports_direct_play && !transcode))
            .or(info.media_sources.first())
            .cloned()
            .ok_or(ApiError::Status(404))?;
        let converted = source.transcoding_url.is_some() && (transcode || !source.supports_direct_play);
        let (audio, subtitle) = (choose_audio(&source, want), choose_subtitle(&source, want));
        let live = source.live_stream_id.clone();
        // A channel's streams are mostly anybody's guess, and asking twice takes seconds.
        if converted && (live.is_none() || want.audio.is_some() || want.subtitle.is_some()) {
            // Now that the streams are known, ask again for the right ones.
            let streams = Streams { source: &source.id, audio, subtitle, live: live.as_deref() };
            info = self.client.playback_info(id, quality.max_bitrate(), false, Some(&streams)).await?;
            let same = info.media_sources.iter().position(|s| s.id == source.id).unwrap_or(0);
            source = info.media_sources.get(same).cloned().ok_or(ApiError::Status(404))?;
        }
        let (url, method) = match &source.transcoding_url {
            Some(url) if converted => (self.client.resolve(url)?, PlayMethod::Transcode),
            _ => (self.client.direct_url(&item, &source, info.play_session_id.as_deref())?, PlayMethod::DirectPlay),
        };
        let conversion = (method == PlayMethod::Transcode).then(|| conversion(&url));
        let of = |kind: &'static str| source.media_streams.iter().filter(move |s| s.kind == kind);
        // Playing the original, the player finds those inside it by itself, and only has to be told
        // about files beside it. Converting leaves them all out, and the server hands them over as
        // files, or draws them into the picture.
        let file = |s: &&MediaStream| s.delivery_url.is_some() && (converted || s.is_external);
        let subtitles = of("Subtitle")
            .filter(file)
            .filter_map(|s| {
                let url = self.client.resolve(s.delivery_url.as_deref()?).ok()?;
                Some(Subtitle {
                    stream: s.index,
                    url: self.relay.of(&url),
                    title: title_of(s),
                    language: s.language.clone().unwrap_or_default(),
                    selected: subtitle == Some(s.index),
                })
            })
            .collect();
        let offer = |s: &MediaStream, chosen: Option<i32>| Offer {
            stream: s.index,
            title: title_of(s),
            selected: chosen == Some(s.index),
        };
        let (audio, drawn) = if converted {
            (
                of("Audio").map(|s| offer(s, audio)).collect(),
                of("Subtitle").filter(|s| s.delivery_url.is_none()).map(|s| offer(s, subtitle)).collect(),
            )
        } else {
            Default::default()
        };
        let next = match (&item.series_id, item.kind) {
            (Some(series), ItemKind::Episode) => self.next_episode(series, id).await,
            _ => None,
        };
        let position = jellyvision_api::ticks_to_seconds(item.user_data.playback_position_ticks);
        Ok(Playback {
            url: self.relay.of(&url),
            start: if from_start || live.is_some() { 0.0 } else { position },
            subtitles,
            audio,
            drawn,
            segments: segments.unwrap_or_default(),
            method,
            conversion,
            next,
            source: source.id.clone(),
            session: info.play_session_id.clone(),
            live: live.or(source.live_stream_id),
            item,
        })
    }

    async fn next_episode(&self, series: &str, id: &str) -> Option<Item> {
        let after = |mut episodes: Vec<Item>| {
            let at = episodes.iter().position(|e| e.id == id)?;
            (at + 1 < episodes.len()).then(|| (episodes.swap_remove(at + 1), episodes.swap_remove(at)))
        };
        let key = series.to_owned();
        let stored = self.db(move |s| s.children(&key, ItemKind::Episode)).await?;
        // Home rows store single episodes, so there may be gaps until the series' page was opened.
        // Only a direct successor is certain.
        if let Some((next, this)) = after(stored)
            && next.parent_index_number == this.parent_index_number
            && next.index_number.zip(this.index_number).is_some_and(|(n, t)| n == t + 1)
        {
            return Some(next);
        }
        after(self.client.episodes(series).await.ok()?).map(|(next, _)| next)
    }

    async fn send_reports(self: Arc<Self>, mut due: UnboundedReceiver<Due>) {
        while let Some(next) = due.recv().await {
            match next {
                // Outdated by what came in while the server was slow to answer.
                Due::Tick(t) if t.kind == TickKind::Progress && !due.is_empty() => {}
                Due::Tick(tick) => self.report(tick).await,
                Due::Place(place) => self.keep_place(place).await,
                Due::Flush(done) => drop(done),
            }
        }
    }

    /// Keeps it here first, so that it is there without the server too.
    async fn keep_place(&self, place: Place) {
        let Place { item, ticks, share } = place;
        let id = item.clone();
        let order = self.telling.lock().await;
        let changed = self
            .db(move |s| {
                s.queue_position(&item, ticks)?;
                s.update_user_data(&item, |d| {
                    d.playback_position_ticks = ticks;
                    d.played_percentage = Some(f64::from(share) * 100.0);
                    d.played = false;
                })
            })
            .await
            .flatten();
        if let Some(item) = changed {
            self.out.send(Event::UserData { id, data: item.user_data });
            self.library_version.send_modify(|v| *v += 1);
        }
        drop(order);
        self.send_places().await;
    }

    async fn send_places(&self) {
        for (id, ticks) in self.db(|s| s.queued_positions()).await.unwrap_or_default() {
            match self.client.save_position(&id, ticks).await {
                Err(e) if e.is_transient() || matches!(e, ApiError::Unauthorized) => return self.note(&e.into()),
                // The answer says nothing that isn't known, or the server has made up its mind.
                _ => self.out.network(Network::Online),
            }
            self.db(move |s| s.unqueue_position(&id, ticks)).await;
        }
    }

    async fn report(&self, tick: Tick) {
        let p = &tick.playback;
        let report = PlaybackReport {
            item_id: p.item.id.clone(),
            media_source_id: p.source.clone(),
            play_session_id: p.session.clone(),
            position_ticks: seconds_to_ticks(tick.time),
            is_paused: tick.paused,
            is_muted: tick.muted,
            can_seek: p.live.is_none(),
            play_method: p.method,
            audio_stream_index: tick.audio,
            // Silence would mean that nothing is known.
            subtitle_stream_index: Some(tick.subtitle.unwrap_or(-1)),
            volume_level: tick.volume.round() as i32,
            repeat_mode: tick.repeat.as_str(),
            playback_order: if tick.shuffled { "Shuffle" } else { "Default" },
            live_stream_id: p.live.clone(),
        };
        let id = p.item.id.clone();
        let keep = async |data: UserData| {
            let (item, stored) = (id.clone(), data.clone());
            let _order = self.telling.lock().await;
            self.db(move |s| s.update_user_data(&item, |d| *d = stored)).await;
            self.out.send(Event::UserData { id: id.clone(), data });
            self.library_version.send_modify(|v| *v += 1);
        };
        // Nobody carries on with a channel where they left it.
        let stopped = tick.kind == TickKind::Stop && p.live.is_none();
        if stopped {
            // Our own idea of the place first: the server may be gone, or the app before it answers.
            let total = p.item.run_time_ticks.filter(|t| *t > 0);
            let percent = total.map(|t| report.position_ticks as f64 / t as f64 * 100.0);
            let before = p.item.user_data.clone();
            // Past nine tenths Jellyfin calls it watched, unless its owner chose otherwise.
            keep(if percent.is_some_and(|p| p > 90.0) {
                UserData { playback_position_ticks: 0, played_percentage: None, played: true, ..before }
            } else {
                UserData { playback_position_ticks: report.position_ticks, played_percentage: percent, ..before }
            })
            .await;
        }
        let sent = match tick.kind {
            TickKind::Start => self.client.report_start(&report).await,
            TickKind::Progress => self.client.report_progress(&report).await,
            TickKind::Stop => self.client.report_stop(&report).await,
        };
        self.heard(sent);
        if !stopped {
            return;
        }
        // Whether it now counts as watched is the server's call.
        if let Ok(item) = self.client.item(&id).await {
            keep(item.user_data).await;
        }
    }

    // ---- Background work ----

    /// Syncs every library, then again now and then; sooner, and ever more patiently, while the
    /// server is away.
    async fn keep_in_sync(self: Arc<Self>) {
        let mut retry = Duration::from_secs(5);
        loop {
            self.syncing.send_replace(true);
            let result = self.sync_once().await;
            self.syncing.send_replace(false);
            let wait = match result {
                Ok(()) => {
                    self.out.network(Network::Online);
                    retry = Duration::from_secs(5);
                    RESYNC
                }
                Err(e) => {
                    self.note(&e);
                    let wait = retry;
                    retry = (retry * 2).min(Duration::from_secs(5 * 60));
                    wait
                }
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = self.refresh.notified() => {}
            }
        }
    }

    async fn sync_once(&self) -> Result<(), CacheError> {
        let views = self.client.views().await?;
        self.out.network(Network::Online);
        if let Ok(yes) = self.client.administers().await {
            self.out.send(Event::Administers(yes));
        }
        self.send_marks().await;
        self.send_places().await;
        for view in &views {
            let bump = || self.library_version.send_modify(|v| *v += 1);
            sync::library(&self.store, &self.client, view, bump).await?;
        }
        Ok(())
    }

    /// Keeps the line open on which the server calls.
    async fn listen(self: Arc<Self>) {
        let mut retry = Duration::from_secs(5);
        let mut missed = false;
        let (tell, told) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(self.clone().pass_on(told));
        loop {
            if let Ok(mut line) = self.client.socket().await {
                // Without it others can't pick this app, which is no reason not to listen.
                let _ = self.client.announce().await;
                if std::mem::replace(&mut missed, true) {
                    // Whatever changed meanwhile, nobody told.
                    self.refresh.notify_one();
                }
                retry = Duration::from_secs(5);
                self.heed(&mut line, &tell).await;
                if self.grouped.swap(false, Ordering::SeqCst) {
                    // What the others did meanwhile is anyone's guess, so this device is out.
                    self.out.send(Event::GroupLost);
                    let _ = self.client.ask(&Ask::Leave, 0).await;
                }
            }
            // Some servers sit behind something that lets no such line through.
            tokio::time::sleep(retry).await;
            retry = (retry * 2).min(Duration::from_secs(5 * 60));
        }
    }

    /// Returns once the server hung up, or has been silent for too long.
    async fn heed(self: &Arc<Self>, line: &mut Socket, group: &UnboundedSender<(GroupNews, Moment)>) {
        let mut every = Duration::from_secs(30);
        let mut heard = Instant::now();
        let mut due = heard + every;
        loop {
            let news = tokio::select! {
                news = line.next() => news,
                () = tokio::time::sleep_until(due) => {
                    due = Instant::now() + every;
                    if heard.elapsed() > every * 4 || line.keep_alive().await.is_err() {
                        return;
                    }
                    continue;
                }
            };
            let Some(news) = news else { return };
            heard = Instant::now();
            match news {
                News::KeepAlive(seconds) => {
                    every = Duration::from_secs((seconds / 2).max(1));
                    due = Instant::now();
                }
                News::LibraryChanged => self.refresh.notify_one(),
                News::Group(news) => {
                    let when = match &news {
                        GroupNews::Order(o) => self.moment(o.when),
                        _ => Moment::now(),
                    };
                    drop(group.send((news, when)));
                }
                News::UserData(all) => {
                    let shared = self.clone();
                    drop(tokio::spawn(async move { shared.marked_elsewhere(all).await }));
                }
                News::Order(Order::Play { items, at, start, how }) => {
                    let shared = self.clone();
                    drop(tokio::spawn(async move {
                        if let Some(items) = shared.heard(shared.client.items_by_id(&items).await) {
                            shared.out.send(Event::PlayThese { items, at, start, how });
                        }
                    }));
                }
                News::Order(order) => self.out.send(Event::Order(order)),
            }
        }
    }

    // ---- Watching together ----

    /// The server's clock, in milliseconds since 1970.
    fn server_time(&self) -> i64 {
        // The answer that took the least time says it best.
        let clock = self.clock.lock().unwrap();
        now_ms() + clock.iter().min_by_key(|c| c.0).map_or(0, |c| c.1)
    }

    fn moment(&self, when: i64) -> Moment {
        Moment { ahead: (when - self.server_time()) as f64 / 1000.0, ..Moment::now() }
    }

    /// Compares clocks, and tells the server how far away this device is.
    async fn compare_clocks(&self) {
        let sent = now_ms();
        let Ok((got, answered)) = self.client.time().await else { return };
        let back = now_ms();
        let trip = ((back - sent) - (answered - got)).max(0);
        {
            let mut clock = self.clock.lock().unwrap();
            clock.push_back((trip, ((got - sent) + (answered - back)) / 2));
            // Clocks drift, and networks change.
            if clock.len() > 8 {
                clock.pop_front();
            }
        }
        let _ = self.client.ping(trip / 2).await;
    }

    async fn stay_together(self: Arc<Self>, mut asked: UnboundedReceiver<Joint>) {
        let mut compare = Instant::now();
        loop {
            let ask = tokio::select! {
                ask = asked.recv() => ask,
                () = tokio::time::sleep_until(compare), if self.grouped.load(Ordering::SeqCst) => {
                    self.compare_clocks().await;
                    compare = Instant::now() + CLOCKS;
                    continue;
                }
            };
            let ask = match ask {
                None => return,
                Some(Joint::Ask(ask)) => ask,
                Some(Joint::Play { items, at, start, on }) => self.to_play(items, at, start, on).await,
            };
            let entering = matches!(ask, Ask::New(_) | Ask::Join(_));
            if entering {
                // Before the first order arrives, which only means something with the right time.
                for _ in 0..3 {
                    self.compare_clocks().await;
                }
                compare = Instant::now() + CLOCKS;
                self.grouped.store(true, Ordering::SeqCst);
            }
            let done = self.client.ask(&ask, self.server_time()).await;
            if entering && done.is_err() || ask == Ask::Leave {
                self.grouped.store(false, Ordering::SeqCst);
            }
            match (&done, &ask) {
                (Ok(()), _) => {}
                (Err(ApiError::Status(403)), Ask::New(_)) => {
                    self.out.send(Event::Error(Trouble::MayNotStartGroups));
                }
                (Err(ApiError::Status(403)), Ask::Join(_)) => {
                    self.out.send(Event::Error(Trouble::MayNotJoinGroups));
                }
                // Only those in a group may ask it for something.
                (Err(ApiError::Status(403)), _) => self.out.send(Event::Group(GroupNews::NotIn)),
                (Err(_), Ask::Ready(_) | Ask::Buffering(_) | Ask::Ignore(_)) => {}
                (Err(e), _) => self.out.send(Event::Error(Trouble::Group(e.clone()))),
            }
            self.heard(done);
        }
    }

    /// An episode on its own goes on with those after it, as it does for one person: added later,
    /// everybody's device would add them.
    async fn to_play(&self, items: Vec<Item>, at: usize, start: f64, on: bool) -> Ask {
        let mut ids: Vec<_> = items.iter().map(|i| i.id.clone()).collect();
        if let [Item { kind: ItemKind::Episode, id, series_id: Some(series), .. }] = &items[..]
            && on
            && let Ok(all) = self.client.episodes(series).await
        {
            let rest = all.into_iter().map(|e| e.id).skip_while(|e| e != id).take(TOGETHER);
            let rest: Vec<_> = rest.collect();
            if !rest.is_empty() {
                ids = rest;
            }
        }
        Ask::Queue { items: ids, at, start }
    }

    /// One at a time: an order is of no use before the queue it is about.
    async fn pass_on(self: Arc<Self>, mut news: UnboundedReceiver<(GroupNews, Moment)>) {
        let mut known: HashMap<String, Item> = HashMap::new();
        while let Some((news, when)) = news.recv().await {
            let event = match news {
                GroupNews::Queue(queue) => {
                    let mut new: Vec<_> = queue.entries.iter().map(|e| e.1.clone()).collect();
                    new.retain(|id| !known.contains_key(id));
                    if !new.is_empty()
                        && let Some(items) = self.heard(self.client.items_by_id(&new).await)
                    {
                        known.extend(items.into_iter().map(|i| (i.id.clone(), i)));
                    }
                    let item = |id: &String| {
                        let unknown = || Item { id: id.clone(), name: "Unknown title".into(), ..Item::default() };
                        known.get(id).cloned().unwrap_or_else(unknown)
                    };
                    Event::GroupQueue(queue.entries.iter().map(|e| item(&e.1)).collect(), queue)
                }
                GroupNews::Order(order) => Event::GroupOrder(order, when),
                other => {
                    if matches!(other, GroupNews::Left | GroupNews::NotIn | GroupNews::Gone | GroupNews::Denied) {
                        self.grouped.store(false, Ordering::SeqCst);
                    }
                    Event::Group(other)
                }
            };
            self.out.send(event);
        }
    }

    /// Something was watched or liked at another device; or here, and this is the echo.
    async fn marked_elsewhere(&self, all: Vec<(String, UserData)>) {
        let _order = self.telling.lock().await;
        let ours = self.db(|s| s.queued_marks()).await.unwrap_or_default();
        let places = self.db(|s| s.queued_positions()).await.unwrap_or_default();
        for (id, mut data) in all {
            // What was changed here since counts, and the server is about to hear of it.
            if ours.iter().any(|m| m.0 == id) || places.iter().any(|p| p.0 == id) {
                continue;
            }
            let (item, stored) = (id.clone(), data.clone());
            let kept = self.db(move |s| {
                s.update_user_data(&item, |d| {
                    // Of a book only this device knows how much of it that is.
                    let share =
                        d.played_percentage.filter(|_| d.playback_position_ticks == stored.playback_position_ticks);
                    *d = UserData { played_percentage: stored.played_percentage.or(share), ..stored }
                })
            });
            if let Some(item) = kept.await.flatten() {
                data = item.user_data;
            }
            self.out.send(Event::UserData { id, data });
        }
        self.library_version.send_modify(|v| *v += 1);
    }

    async fn fetch_art(self: Arc<Self>) {
        let mut downloads = JoinSet::new();
        loop {
            while downloads.len() < DOWNLOADS {
                let next = self.wanted.lock().unwrap_or_else(PoisonError::into_inner).pop();
                let Some(image) = next else { break };
                let shared = self.clone();
                downloads.spawn(async move {
                    let bytes = match shared.art.fetch(&shared.client, &image).await {
                        Ok(bytes) => Some(bytes),
                        Err(e) => {
                            shared.note(&e);
                            None
                        }
                    };
                    shared.out.send(Event::Art { image, bytes });
                });
            }
            tokio::select! {
                () = self.art_bell.notified(), if downloads.len() < DOWNLOADS => {}
                Some(_) = downloads.join_next() => {}
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.wanted.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

/// Whether the home page has a row for what is new in this library.
pub fn shows_latest(view: &Item) -> bool {
    matches!(
        view.collection_type.as_deref(),
        Some("movies" | "tvshows" | "homevideos" | "photos" | "musicvideos" | "music" | "books") | None
    )
}

fn title_of(s: &MediaStream) -> String {
    s.display_title.clone().or_else(|| s.language.clone()).unwrap_or_else(|| format!("Track {}", s.index))
}

/// The first language of `languages` that any of `streams` is in.
fn in_language<'a>(streams: &[&'a MediaStream], languages: &[String]) -> Option<&'a MediaStream> {
    languages.iter().find_map(|l| {
        let mut spoken =
            streams.iter().copied().filter(|s| s.language.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(l)));
        // Forced ones only translate the odd sign, and there is usually a full set beside them.
        let first = spoken.next()?;
        Some(if first.is_forced { spoken.find(|s| !s.is_forced).unwrap_or(first) } else { first })
    })
}

/// The sound for a converted video, chosen as the player would from the whole file.
fn choose_audio(source: &MediaSource, want: &Want) -> Option<i32> {
    let all: Vec<_> = source.media_streams.iter().filter(|s| s.kind == "Audio").collect();
    let known = |n: &i32| all.iter().any(|s| s.index == *n);
    want.audio
        .filter(known)
        .or_else(|| in_language(&all, &want.audio_languages).map(|s| s.index))
        .or(source.default_audio_stream_index.filter(known))
        .or_else(|| all.iter().find(|s| s.is_default).or(all.first()).map(|s| s.index))
}

fn choose_subtitle(source: &MediaSource, want: &Want) -> Option<i32> {
    let all: Vec<_> = source.media_streams.iter().filter(|s| s.kind == "Subtitle").collect();
    if let Some(picked) = want.subtitle {
        return picked.filter(|n| all.iter().any(|s| s.index == *n));
    }
    // Someone put a file beside the video for it to be used, but few say in its name what language
    // it is in. One that does, and in another language than asked for, stays off.
    let beside = || {
        let fits = |s: &&&MediaStream| {
            let unknown = s.language.as_deref().is_none_or(|l| l.is_empty() || l.eq_ignore_ascii_case("und"));
            s.is_external && !s.is_forced && (unknown || want.subtitle_languages.is_empty())
        };
        all.iter().find(fits).copied()
    };
    let chosen =
        in_language(&all, &want.subtitle_languages).or(all.iter().find(|s| s.is_default).copied()).or_else(beside);
    chosen.filter(|_| want.show_subtitles).map(|s| s.index)
}

/// The series whose seasons and episodes belong on this item's page.
fn series_of(item: &Item) -> Option<String> {
    match item.kind {
        ItemKind::Series => Some(item.id.clone()),
        ItemKind::Season | ItemKind::Episode => item.series_id.clone(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Subtitles from what tells them apart: language, whether a file, default, forced.
    fn chosen(streams: &[(&str, bool, bool, bool)], languages: &[&str], show: bool) -> Option<i32> {
        let stream = |(index, &(language, is_external, is_default, is_forced)): (usize, &(&str, bool, bool, bool))| {
            let language = (!language.is_empty()).then(|| language.to_owned());
            MediaStream {
                kind: "Subtitle".into(),
                index: index as i32,
                language,
                is_external,
                is_default,
                is_forced,
                ..Default::default()
            }
        };
        let source =
            MediaSource { media_streams: streams.iter().enumerate().map(stream).collect(), ..Default::default() };
        let subtitle_languages = languages.iter().map(|&l| l.to_owned()).collect();
        choose_subtitle(&source, &Want { subtitle_languages, show_subtitles: show, ..Want::default() })
    }

    #[test]
    fn a_subtitle_file_beside_the_video_shows_unless_something_fits_better() {
        let (inside, file, english_file) =
            (("ger", false, false, false), ("", true, false, false), ("eng", true, false, false));
        assert_eq!(chosen(&[file], &["en", "eng"], true), Some(0), "a file of no known language");
        assert_eq!(chosen(&[file], &["en", "eng"], false), None, "not with subtitles off");
        assert_eq!(chosen(&[file, english_file], &["en", "eng"], true), Some(1), "the right language goes first");
        assert_eq!(chosen(&[inside, english_file], &["de", "ger"], true), Some(0), "also inside the video");
        assert_eq!(chosen(&[english_file], &["de", "ger"], true), None, "the wrong language stays off");
        assert_eq!(chosen(&[inside, english_file], &[], true), Some(1), "any will do without a preference");
        assert_eq!(chosen(&[file, ("ger", false, true, false)], &[], true), Some(1), "the video's own default");
        assert_eq!(
            chosen(&[("eng", false, false, true), english_file], &["eng"], true),
            Some(1),
            "forced is no full set"
        );
        assert_eq!(chosen(&[("", true, false, true)], &[], true), None);
        assert_eq!(chosen(&[inside], &[], true), None);
    }
}
