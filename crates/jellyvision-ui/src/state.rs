use crate::acts::Acting;
use crate::art::{self, Art};
use crate::desk::Cover;
use crate::lang::{tr, trf};
use crate::leaf::Leafing;
use crate::manage::{Office, Thing};
use crate::pages::add_to::Adding;
use crate::pages::live::LiveTv;
use crate::queue::Queue;
use crate::read::Reading;
use crate::remote::Casting;
use crate::theme::{Theme, theme};
use crate::together::{Meeting, Party};
use crate::typing::Typing;
use crate::video::Video;
use crate::watch::Watching;
use jellyvision_core::{
    Account, Card, Command, Config, Detail, Engine, Event, Facets, Gather, HomeRow, ImageRef, Item, ItemKind, Network,
    Password, Picture, SignInError, View, api::User, api::UserData,
};
use jellyvision_player::{Device, Fit, Preferences};
use rune::{Key, KeyEvent, Live, TextEdit, Tx, Waker};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// How long the pointer rests on a card before the home page follows it.
const REST: f64 = 0.28;

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    Library(String),
    Detail(String),
    Search,
    Live,
    Settings,
    /// The dashboard.
    Office,
    /// Something in the dashboard.
    Of(Thing),
}

impl Page {
    pub fn key(&self) -> String {
        match self {
            Self::Home => "page-home".into(),
            Self::Library(id) => format!("page-library-{id}"),
            Self::Detail(id) => format!("page-detail-{id}"),
            Self::Search => "page-search".into(),
            Self::Live => "page-live".into(),
            Self::Settings => "page-settings".into(),
            Self::Office => "page-office".into(),
            Self::Of(thing) => format!("page-of-{}", thing.key()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The saved account is being read; a moment.
    Starting,
    SignIn,
    Browsing,
}

#[derive(Default)]
pub(crate) struct SignIn {
    pub address: TextEdit,
    pub name: TextEdit,
    pub password: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// Somebody who isn't on the list of accounts, or no longer signed in, is signing in.
    pub new: bool,
    /// Who the server says there is.
    pub users: Vec<User>,
    /// The server's name once it was found.
    pub server: Option<String>,
    pub code: Option<String>,
}

pub(crate) struct Shelf {
    pub id: String,
    pub view: View,
    pub cards: Arc<[Card]>,
    pub facets: Arc<Facets>,
    pub syncing: bool,
    pub version: u64,
    /// Where each letter begins, when sorted by name.
    pub letters: Vec<(char, usize)>,
}

pub(crate) struct Results {
    pub query: String,
    pub items: Vec<Item>,
    /// The server may still add to them.
    pub searching: bool,
}

/// The item the home page is about, and the one it will be about once its picture is there.
#[derive(Default)]
pub(crate) struct Spotlight {
    pub shown: Option<Item>,
    next: Option<(Item, f64)>,
}

pub struct Ui {
    pub(crate) engine: Engine,
    pub(crate) config: Config,
    pub(crate) theme: Theme,
    pub(crate) art: Art,
    pub(crate) video: Video,
    pub(crate) stage: Stage,
    pub(crate) sign_in: SignIn,
    pub(crate) account: Option<Account>,
    /// Never empty; the last one is showing. With each, what had focus when it was left.
    pages: Vec<(Page, Option<String>)>,
    /// Pages left by going back, the last one first in line to return to.
    pub(crate) ahead: Vec<(Page, Option<String>)>,
    pub(crate) scrolls: Rc<RefCell<HashMap<String, f32>>>,
    pub(crate) network: Network,
    pub(crate) libraries: Arc<[Item]>,
    /// Every row there is, and those that are shown, in their order.
    pub(crate) rows: Vec<HomeRow>,
    pub(crate) home: Option<Vec<HomeRow>>,
    /// The dialog for the order of the home page is open.
    pub(crate) arranging: bool,
    pub(crate) spotlight: Spotlight,
    pub(crate) shelf: Option<Shelf>,
    /// How each library was last arranged.
    pub(crate) views: HashMap<String, View>,
    /// The library page shows all there is to filter by.
    pub(crate) filtering: bool,
    pub(crate) detail: Option<Detail>,
    pub(crate) detail_failed: Option<String>,
    pub(crate) season: Option<String>,
    /// Which version of a title was picked, by the title's id.
    pub(crate) versions: HashMap<String, String>,
    /// The player shows how it plays.
    pub(crate) inspecting: bool,
    pub(crate) live: LiveTv,
    pub(crate) office: Office,
    pub(crate) query: TextEdit,
    pub(crate) results: Option<Results>,
    /// Photos or pages that are looked at one by one, over the page.
    pub(crate) leafing: Option<Leafing>,
    /// A book that is being read.
    pub(crate) reading: Option<Reading>,
    /// One on its way, and how much of it is here.
    pub(crate) opening: Option<(Item, f32)>,
    /// Which one couldn't be opened, and why.
    pub(crate) unread: Option<(String, String)>,
    pub(crate) watching: Option<Watching>,
    /// Several things to play. Without one, an episode is still followed by the next.
    pub(crate) queue: Option<Queue>,
    /// The page about the music is open.
    pub(crate) listening: bool,
    /// It shows the words rather than the queue, for songs that have them.
    pub(crate) words: bool,
    /// Songs asked for to play, and whether in any order.
    pub(crate) gathering: Option<(Gather, bool)>,
    /// The picture for the system's media controls.
    pub(crate) cover: Option<Cover>,
    /// When a media key last did something, by whichever way it came.
    pub(crate) media_key: Option<std::time::Instant>,
    /// Whether the window fills the screen, as of the last view.
    pub(crate) full: Cell<bool>,
    /// The frame rate the screen was asked to fit.
    pub(crate) fitted: Option<f64>,
    /// Where sound can go, as far as the player has said.
    pub(crate) devices: Arc<[Device]>,
    /// The open "Add to a playlist" dialog.
    pub(crate) adding: Option<Adding>,
    pub(crate) casting: Option<Casting>,
    /// The list of accounts is open.
    pub(crate) switching: bool,
    /// The sign-in page that is about to come is for one more account.
    pub(crate) adding_account: bool,
    /// The open menu of a title.
    pub(crate) acting: Option<Acting>,
    /// The keyboard on screen, for a controller.
    pub(crate) typing: Option<Typing>,
    /// The list of keys and buttons is open.
    pub(crate) helping: bool,
    pub(crate) meeting: Option<Meeting>,
    /// When the dialog was last open, until its closing is dealt with.
    pub(crate) met: Option<f64>,
    pub(crate) party: Option<Party>,
    /// A group was asked for that is to go on with what plays here.
    pub(crate) founding: bool,
    pub(crate) notice: Option<(String, f64)>,
    /// Brightness of the scenery behind a page, dimmed as the page scrolls over it.
    pub(crate) scenery: Live<f32>,
    pub(crate) clock: f64,
    /// Counts views, to tell which pictures are in use.
    pub(crate) frame: Cell<u64>,
    /// The window's measurements, noted by the view.
    pub(crate) room: Cell<crate::parts::Room>,
    /// Real pixels per point, noted by the view.
    pub(crate) density: Cell<f32>,
    /// Whether the window has the keyboard, noted by the view.
    pub(crate) in_front: Cell<bool>,
}

impl Ui {
    pub fn new(engine: Engine, config: Config, video: Video, waker: Waker) -> Self {
        video.prefer(preferences(&config));
        crate::lang::speak(&config.language);
        Self {
            theme: theme(config.theme),
            art: Art::new(waker),
            engine,
            config,
            video,
            stage: Stage::Starting,
            sign_in: SignIn::default(),
            account: None,
            pages: vec![(Page::Home, None)],
            ahead: Vec::new(),
            scrolls: Rc::default(),
            network: Network::Online,
            libraries: Arc::new([]),
            rows: Vec::new(),
            home: None,
            arranging: false,
            spotlight: Spotlight::default(),
            shelf: None,
            views: HashMap::new(),
            filtering: false,
            detail: None,
            detail_failed: None,
            season: None,
            versions: HashMap::new(),
            inspecting: false,
            live: LiveTv::default(),
            query: TextEdit::default(),
            results: None,
            leafing: None,
            reading: None,
            opening: None,
            unread: None,
            watching: None,
            queue: None,
            listening: false,
            words: true,
            gathering: None,
            cover: None,
            media_key: None,
            full: Cell::new(false),
            fitted: None,
            devices: Arc::new([]),
            adding: None,
            casting: None,
            switching: false,
            adding_account: false,
            acting: None,
            typing: None,
            helping: false,
            office: Office::default(),
            meeting: None,
            met: None,
            party: None,
            founding: false,
            notice: None,
            scenery: Live::new(1.0),
            clock: 0.0,
            frame: Cell::new(0),
            room: Cell::new(crate::parts::Room::new((1280.0, 800.0))),
            density: Cell::new(1.0),
            in_front: Cell::new(true),
        }
    }

    // ---- News from the background ----

    pub(crate) fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.clock = clock;
        let mut changed = false;
        while let Some(event) = self.engine.try_event() {
            changed |= self.on_event(event, tx);
        }
        changed |= self.art.poll(self.frame.get());
        changed |= self.follow_spotlight(tx);
        changed |= self.follow_playback(tx);
        self.fit_screen();
        changed |= self.follow_leaf(tx);
        changed |= self.follow_reading(tx);
        changed |= self.follow_live(tx);
        self.follow_office(tx);
        self.follow_casting(tx);
        changed |= self.follow_group(tx);
        changed |= self.follow_system_controls(tx);
        if !self.player_in_front()
            && *self.page() == Page::Settings
            && let Ok(Some(status)) = self.video.status()
            && status.devices != self.devices
        {
            self.devices = status.devices;
            changed = true;
        }
        if let Some((_, until)) = self.notice {
            if clock >= until {
                self.notice = None;
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64(until - clock));
            }
        }
        changed
    }

    fn on_event(&mut self, event: Event, tx: &mut Tx) -> bool {
        match event {
            Event::ServerFound { name, quick_connect, users } => {
                self.art.retry_missing();
                self.sign_in.busy = false;
                self.sign_in.users = users;
                self.sign_in.server = Some(name);
                self.sign_in.code = quick_connect;
                let known = !self.sign_in.name.text.is_empty();
                tx.focus_when_shown(if known { "sign-in-password" } else { "sign-in-name" }, false);
            }
            Event::SignInFailed(e) => {
                self.sign_in.busy = false;
                self.sign_in.error = Some(match e {
                    SignInError::BadAddress => tr("That address doesn't lead to a Jellyfin server.").into(),
                    SignInError::Unreachable => {
                        tr("Nothing answers there. Check the address and that the server is running.").into()
                    }
                    SignInError::WrongPassword => tr("That name and password don't match.").into(),
                    SignInError::NotSaved(why) => trf!("Your sign-in couldn't be stored safely: {why}", why = why),
                    SignInError::Other(e) => crate::trouble::reason(&e),
                });
            }
            Event::Accounts(all) => self.config.accounts = all,
            Event::SignedIn(account) => {
                self.forget_session(tx);
                self.art.retry_missing();
                self.sign_in = SignIn::default();
                self.config.account = Some(account.clone());
                self.account = Some(account);
                self.stage = Stage::Browsing;
                self.engine.send(Command::Home);
                tx.focus_when_shown("play", false);
            }
            Event::SignedOut { expired, who } => {
                self.forget_session(tx);
                self.config.account = None;
                self.stage = Stage::SignIn;
                self.account = None;
                let who = who.unwrap_or_else(|| Account { user_name: String::new(), ..Account::default() });
                self.sign_in = SignIn { address: TextEdit::new(who.server), ..SignIn::default() };
                if expired {
                    // It is known who it was; only the password is missing.
                    self.sign_in.new = true;
                    self.sign_in.name = TextEdit::new(who.user_name);
                    self.sign_in.error = Some(tr("You were signed out. Sign in again to carry on.").into());
                }
                self.sign_in.new |= std::mem::take(&mut self.adding_account);
                if self.picking_account() {
                    tx.focus_when_shown("account-0", tx.focus_visible());
                } else {
                    tx.focus_when_shown("sign-in-address", false);
                }
            }
            Event::Libraries(libraries) => self.libraries = libraries,
            Event::Administers(yes) => self.administers(yes, tx),
            Event::Looked(topic, seen) => self.looked(topic, seen),
            Event::Done(deed, done) => self.acted(&deed, done, tx),
            Event::Home(rows) => {
                self.rows = rows;
                let rows = self.arranged();
                // The same title again, for what was watched of it meanwhile; else the first one.
                let shown = self.spotlight.shown.as_ref().map(|s| s.id.as_str());
                let same = rows.iter().flat_map(|r| r.items.iter()).find(|i| Some(i.id.as_str()) == shown);
                if let Some(item) = same.or(rows.first().and_then(|r| r.items.first()).filter(|_| shown.is_none())) {
                    self.spotlight.shown = Some(item.clone());
                }
                self.home = Some(rows);
            }
            // An answer from before the last change to the filters says nothing any more.
            Event::Library { id, view, .. } if self.views.get(&id).is_some_and(|v| *v != view) => return false,
            Event::Library { id, view, cards, facets, syncing } => {
                let version = self.shelf.as_ref().map_or(0, |s| s.version + 1);
                let letters = crate::pages::letters(&view, &cards);
                self.shelf = Some(Shelf { id, view, cards, facets, syncing, version, letters });
            }
            Event::Detail(detail) => {
                // A photo that is open wants to be known better, whatever page it lies over.
                if let Some(l) = self.leafing.as_mut().filter(|l| l.item().id == detail.item.id) {
                    l.know(detail.item);
                    return true;
                }
                // A late answer for a page that was left again.
                if *self.page() != Page::Detail(detail.item.id.clone()) {
                    return false;
                }
                if self.detail.as_ref().is_none_or(|d| d.item.id != detail.item.id) {
                    self.season = first_season(&detail);
                    // With nothing to play, a remote starts from here; unless it came back to
                    // where it had been.
                    let gathers = crate::pages::gathers(detail.item.kind);
                    if gathers && self.pages.last().is_some_and(|p| p.1.is_none()) {
                        tx.focus_when_shown("favorite", tx.focus_visible());
                    }
                }
                let mut detail = *detail;
                // The stored copy comes first and has no places to edit by; those shown still hold.
                if let Some(old) = self.detail.as_ref().filter(|d| d.item.id == detail.item.id)
                    && let (Some(old), Some(new)) = (&old.titles, &mut detail.titles)
                    && old.len() == new.len()
                    && old.iter().zip(new.iter()).all(|(a, b)| a.id == b.id)
                {
                    for (old, new) in old.iter().zip(new) {
                        new.playlist_item_id = new.playlist_item_id.take().or_else(|| old.playlist_item_id.clone());
                    }
                }
                self.detail = Some(detail);
            }
            Event::DetailFailed(id) => self.detail_failed = Some(id),
            Event::SearchResults { query, items, searching } => {
                // A late answer to something that isn't being asked any more.
                if query != self.query.text.trim() {
                    return false;
                }
                self.results = Some(Results { query, items, searching });
            }
            Event::Art { image, bytes } => {
                if let Some(cover) = self.cover.as_mut().filter(|c| c.image == image) {
                    cover.file = bytes.as_deref().map(Into::into);
                }
                self.art.arrived(&image, bytes);
                return false;
            }
            Event::ArtDropped(image) => {
                self.art.dropped(&image);
            }
            Event::UserData { id, data } => self.update_marks(&id, &data),
            Event::Gathered { what, items } => {
                let asked = self.gathering.take_if(|g| g.0 == what);
                let Some((_, shuffle)) = asked else { return false };
                if items.is_empty() {
                    self.say(tr("There are no songs to play.").into());
                } else {
                    self.play_all(items, 0, shuffle, tx);
                }
            }
            Event::BookComing(id, part) => return self.book_coming(&id, part),
            Event::Book { id, answer } => return self.book_arrived(&id, answer, tx),
            Event::Leaf { id, leaf, answer } => return self.leaf_arrived(&id, leaf, answer),
            Event::Lyrics { song, lines } => {
                let Some(w) = self.watching.as_mut().filter(|w| w.id == song) else { return false };
                let seconds = jellyvision_core::api::ticks_to_seconds;
                w.lyrics = lines.into_iter().map(|l| (l.start.map(seconds), l.text)).collect();
            }
            Event::PlayThese { items, at, start, how } => {
                if self.stage == Stage::Browsing {
                    self.play_these(items, at, start, how, tx);
                }
            }
            Event::Order(order) => {
                if self.stage == Stage::Browsing {
                    self.obey(order, tx);
                }
            }
            Event::Devices(all) => match &mut self.casting {
                Some(c) => c.devices = Some(all),
                None => return false,
            },
            event @ (Event::Groups(_)
            | Event::Group(_)
            | Event::GroupQueue(..)
            | Event::GroupOrder(..)
            | Event::GroupLost) => self.on_group(event, tx),
            event @ (Event::Guide(_)
            | Event::Recordings(_)
            | Event::Schedule { .. }
            | Event::Recorded(_)
            | Event::LiveFailed(_)) => self.on_live(event),
            Event::Playlists(all) => self.playlists_known(all),
            Event::AddedTo(name) => self.say(trf!("Added to {name}", name = name)),
            Event::PlaylistItems { id, items } => match &mut self.detail {
                Some(d) if d.item.id == id => d.titles = Some(items),
                _ => return false,
            },
            Event::Playable(playback) => return self.on_playable(playback),
            Event::PlayFailed(what) => self.on_play_failed(crate::trouble::words(&what)),
            Event::Network(now) => {
                if now == Network::Online {
                    self.art.retry_missing();
                    if self.network == Network::Offline {
                        self.load_page();
                    }
                }
                self.network = now;
            }
            Event::Error(what) => self.say(crate::trouble::words(&what)),
        }
        true
    }

    /// Leaves nothing of what belonged to the last account.
    pub(crate) fn forget_session(&mut self, tx: &mut Tx) {
        self.party = None;
        self.stop_watching(tx);
        self.remember_page();
        self.remember_line();
        (self.leafing, self.reading, self.opening, self.unread) = (None, None, None, None);
        self.pages = vec![(Page::Home, None)];
        self.ahead.clear();
        self.libraries = Arc::new([]);
        self.rows.clear();
        self.home = None;
        self.arranging = false;
        self.spotlight = Spotlight::default();
        self.shelf = None;
        self.views.clear();
        self.versions.clear();
        self.live = LiveTv::default();
        self.office = Office::default();
        self.adding = None;
        self.casting = None;
        self.switching = false;
        self.acting = None;
        self.typing = None;
        self.meeting = None;
        self.detail = None;
        self.results = None;
        self.query = TextEdit::default();
        self.scrolls.borrow_mut().clear();
    }

    fn update_marks(&mut self, id: &str, data: &UserData) {
        let set = |item: &mut Item| {
            if item.id == id {
                item.user_data = data.clone();
            }
        };
        for row in self.home.iter_mut().flatten().chain(&mut self.rows) {
            if row.items.iter().any(|i| i.id == id) {
                let mut items = row.items.to_vec();
                items.iter_mut().for_each(set);
                row.items = items.into();
            }
        }
        if let Some(d) = &mut self.detail {
            set(&mut d.item);
            let titles = d.titles.iter_mut().flatten();
            d.episodes.iter_mut().chain(&mut d.similar).chain(&mut d.seasons).chain(titles).for_each(set);
        }
        self.spotlight.shown.iter_mut().for_each(set);
        self.queue.iter_mut().flat_map(|q| &mut q.items).for_each(set);
        if let Some(playback) = self.watching.as_mut().and_then(|w| w.playback.as_mut())
            && playback.item.id == id
        {
            set(&mut Arc::make_mut(playback).item);
        }
        if let Some(r) = &mut self.results {
            r.items.iter_mut().for_each(set);
        }
        if let Some(l) = &mut self.leafing {
            l.mark(id, data);
        }
    }

    pub(crate) fn say(&mut self, what: String) {
        self.notice = Some((what, self.clock + 5.0));
    }

    // ---- Moving around ----

    pub fn page(&self) -> &Page {
        &self.pages.last().expect("there is always a page").0
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.pages.len() > 1
    }

    pub fn open(&mut self, page: Page, tx: &mut Tx) {
        if *self.page() == page {
            return;
        }
        let focused = tx.focused().map(str::to_owned);
        self.pages.last_mut().expect("there is always a page").1 = focused;
        self.ahead.clear();
        self.scrolls.borrow_mut().remove(&page.key());
        // With a remote, the new page needs a place to start from.
        let start = match &page {
            Page::Detail(_) => Some("play"),
            Page::Search => Some("search-field"),
            _ => None,
        };
        self.pages.push((page, None));
        self.arrive(tx);
        if let Some(key) = start {
            tx.focus_when_shown(key, tx.focus_visible());
        }
    }

    /// From the rail: a fresh start rather than one step deeper.
    pub(crate) fn go(&mut self, page: Page, tx: &mut Tx) {
        if self.pages.len() == 1 && *self.page() == page {
            tx.scroll_to_y(page.key(), 0.0);
            return;
        }
        self.ahead.clear();
        self.pages.truncate(1);
        if page == Page::Home {
            self.arrive(tx);
        } else {
            self.open(page, tx);
        }
    }

    pub(crate) fn back(&mut self, tx: &mut Tx) -> bool {
        if self.pages.len() < 2 {
            return false;
        }
        let focused = tx.focused().map(str::to_owned);
        self.ahead.extend(self.pages.pop().map(|p| (p.0, focused)));
        self.arrive(tx);
        self.refocus(tx);
        true
    }

    /// To the page that was last left by going back.
    pub(crate) fn forward(&mut self, tx: &mut Tx) -> bool {
        let Some(page) = self.ahead.pop() else { return false };
        self.pages.last_mut().expect("there is always a page").1 = tx.focused().map(str::to_owned);
        self.pages.push(page);
        self.arrive(tx);
        self.refocus(tx);
        true
    }

    /// Puts the focus back where it was when the page was left.
    fn refocus(&self, tx: &mut Tx) {
        if let Some(key) = self.pages.last().and_then(|p| p.1.clone()) {
            tx.focus_when_shown(key, tx.focus_visible());
        }
    }

    /// Whether `page` is the one the rail led to on the way here.
    pub(crate) fn is_under(&self, page: &Page) -> bool {
        self.pages.get(1).unwrap_or(&self.pages[0]).0 == *page
    }

    fn arrive(&mut self, tx: &mut Tx) {
        let key = self.page().key();
        let y = self.scrolls.borrow().get(&key).copied().unwrap_or(0.0);
        self.scenery.set(dimmed(y));
        if y > 0.0 {
            tx.scroll_to_instant(key, 0.0, y);
        }
        self.load_page();
    }

    /// Asks for what the page shows. Cached data comes back within a frame or two.
    pub(crate) fn load_page(&mut self) {
        // Whoever left the page no longer waits for the book on it.
        let here = |id: &str| *self.page() == Page::Detail(id.to_owned());
        if self.opening.as_ref().is_some_and(|o| !here(&o.0.id)) {
            self.opening = None;
        }
        let command = match self.page().clone() {
            Page::Home => Command::Home,
            Page::Library(id) => {
                let view = self.views.get(&id).cloned().unwrap_or_default();
                Command::Library { id, view }
            }
            Page::Detail(id) => {
                self.detail_failed = None;
                Command::Detail(id)
            }
            Page::Live => return self.load_live(),
            Page::Settings => return self.video.start(),
            Page::Office | Page::Of(_) => return self.load_office(),
            Page::Search => return,
        };
        self.engine.send(command);
    }

    pub(crate) fn arrange(&mut self, change: impl FnOnce(&mut View), tx: &mut Tx) {
        let Page::Library(id) = self.page().clone() else { return };
        let mut view = self.views.get(&id).cloned().unwrap_or_default();
        change(&mut view);
        if let Some(shelf) = &mut self.shelf {
            shelf.view = view.clone();
        }
        self.views.insert(id.clone(), view.clone());
        tx.scroll_to_instant(self.page().key(), 0.0, 0.0);
        self.engine.send(Command::Library { id, view });
    }

    fn shelf_open(&self) -> bool {
        matches!(self.page(), Page::Library(id) if self.shelf.as_ref().is_some_and(|s| s.id == *id))
    }

    /// Plays songs the page doesn't have, once the server has named them.
    pub(crate) fn gather(&mut self, what: Gather, shuffle: bool) {
        self.gathering = Some((what.clone(), shuffle));
        self.engine.send(Command::Gather(what));
    }

    pub(crate) fn search_changed(&mut self) {
        let query = self.query.text.trim().to_owned();
        if query.is_empty() {
            self.results = None;
        } else {
            self.engine.send(Command::Search(query));
        }
    }

    // ---- Spotlight ----

    /// The home page turns to `item`: at once when focus moved there, after a rest under a pointer.
    pub(crate) fn consider(&mut self, item: &Item, at_once: bool, tx: &mut Tx) {
        let delay = if at_once { 0.12 } else { REST };
        self.spotlight.next = Some((item.clone(), self.clock + delay));
        tx.wake_after(Duration::from_secs_f64(delay));
        tx.live_only();
    }

    fn follow_spotlight(&mut self, tx: &mut Tx) -> bool {
        let Some((item, at)) = &self.spotlight.next else { return false };
        if self.clock < *at {
            tx.wake_after(Duration::from_secs_f64(at - self.clock));
            return false;
        }
        if self.spotlight.shown.as_ref().is_some_and(|s| s.id == item.id) {
            self.spotlight.next = None;
            return false;
        }
        // Wait for the scenery, so one picture turns into the next without a gap; but not forever.
        if let Some(image) = self.scenery_image(item) {
            self.art.get(&self.engine, &image, self.frame.get());
            if !self.art.is_settled(&image) && self.clock < at + 1.5 {
                tx.wake_after(Duration::from_millis(200));
                return false;
            }
        }
        self.spotlight.shown = self.spotlight.next.take().map(|(item, _)| item);
        true
    }

    pub(crate) fn scenery_image(&self, item: &Item) -> Option<ImageRef> {
        art::backdrop_of(item, 1280.0 * self.density.get().max(1.0))
    }

    // ---- Doing things ----

    pub(crate) fn connect(&mut self) {
        self.sign_in.error = None;
        self.sign_in.busy = true;
        self.engine.send(Command::Connect(self.sign_in.address.text.clone()));
    }

    pub(crate) fn submit_password(&mut self) {
        self.sign_in.error = None;
        self.sign_in.busy = true;
        let (name, password) = (self.sign_in.name.text.trim().to_owned(), self.sign_in.password.text.clone());
        self.engine.send(Command::SignIn { name, password: Password(password) });
    }

    pub(crate) fn other_server(&mut self, tx: &mut Tx) {
        self.engine.send(Command::CancelSignIn);
        let address = std::mem::take(&mut self.sign_in.address);
        self.sign_in = SignIn { address, new: true, ..SignIn::default() };
        tx.focus_when_shown("sign-in-address", false);
    }

    pub(crate) fn toggle_favorite(&mut self, item: &Item) {
        self.engine.send(Command::SetFavorite(item.id.clone(), !item.user_data.is_favorite));
    }

    pub(crate) fn toggle_played(&mut self, item: &Item) {
        self.engine.send(Command::SetPlayed(item.id.clone(), !item.user_data.played));
    }

    /// Changes a setting, shows it at once and saves it.
    pub(crate) fn configure(&mut self, change: impl FnOnce(&mut Config)) {
        change(&mut self.config);
        self.theme = theme(self.config.theme);
        crate::lang::speak(&self.config.language);
        self.video.prefer(preferences(&self.config));
        self.engine.send(Command::SaveConfig(Box::new(self.config.clone())));
    }

    /// Before the window goes: tell the server where playback stopped. Receiving waits for that.
    pub(crate) fn leave(&mut self) -> std::sync::mpsc::Receiver<()> {
        self.report_stop();
        self.remember_page();
        self.remember_line();
        self.video.stop();
        self.engine.flush()
    }

    // ---- Dialogs ----

    /// Something is open above the page or the player, and the keys are for that.
    pub(crate) fn has_dialog(&self) -> bool {
        self.typing.is_some()
            || self.helping
            || self.acting.is_some()
            || self.adding.is_some()
            || self.casting.is_some()
            || self.switching
            || self.arranging
            || self.meeting.is_some()
            || self.reading.as_ref().is_some_and(|r| r.contents)
            || self.live.showing.is_some()
            || self.office.has_dialog()
    }

    fn on_dialog_key(&mut self, key: &Key, tx: &mut Tx) -> bool {
        match key {
            Key::Function(1) if self.helping => self.helping = false,
            Key::Function(11) => tx.toggle_full_screen(),
            // Who has both a controller and a keyboard may use the keyboard.
            Key::Backspace if self.typing.is_some() => self.type_key(key.clone()),
            Key::Backspace if tx.text_focused() => return false,
            Key::BrowserBack | Key::Backspace => tx.send_key(Key::Escape.into()),
            _ => return false,
        }
        true
    }

    // ---- Keys no control wanted ----

    pub(crate) fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.has_dialog() && !matches!(event.key, Key::Media(_)) {
            return self.on_dialog_key(&event.key, tx);
        }
        let asks = matches!(&event.key, Key::Text(t) if t == "?") && !tx.text_focused();
        if asks || event.key == Key::Function(1) {
            self.toggle_help(tx);
            return true;
        }
        if self.player_in_front() {
            return self.on_player_key(event, tx);
        }
        if !matches!(event.key, Key::Media(_)) {
            if self.leafing.is_some() {
                return self.on_leaf_key(event, tx);
            }
            if self.reading.is_some() {
                return self.on_book_key(event, tx);
            }
        }
        let browsing = self.stage == Stage::Browsing;
        match &event.key {
            Key::Left if event.mods.alt => browsing && self.back(tx),
            Key::Right if event.mods.alt => browsing && self.forward(tx),
            Key::BrowserForward => browsing && self.forward(tx),
            Key::Function(5) if browsing => {
                self.engine.send(Command::Refresh);
                self.load_page();
                self.say(tr("Asking the server for what is new.").into());
                true
            }
            Key::Command(',') if browsing => {
                self.go(Page::Settings, tx);
                true
            }
            // Music goes on below the pages, and these are the keys that still mean it.
            Key::Media(_) if self.watching.is_some() => self.on_player_key(event, tx),
            Key::Text(t) if t == " " && !tx.text_focused() && self.watching.is_some() => {
                self.toggle_pause(tx);
                true
            }
            Key::Escape | Key::BrowserBack => self.stage == Stage::Browsing && self.back(tx),
            Key::Backspace if !tx.text_focused() => self.stage == Stage::Browsing && self.back(tx),
            Key::Function(11) => {
                tx.toggle_full_screen();
                true
            }
            Key::Text(t) if t == "/" && !tx.text_focused() && self.stage == Stage::Browsing => {
                self.go(Page::Search, tx);
                true
            }
            Key::Text(t) if browsing && !tx.text_focused() && self.shelf_open() => {
                t.chars().next().is_some_and(|c| self.go_to_letter(c, true, tx))
            }
            Key::Command('f') if self.stage == Stage::Browsing => {
                self.go(Page::Search, tx);
                true
            }
            _ => false,
        }
    }
}

fn preferences(c: &Config) -> Preferences {
    Preferences {
        fit: match c.picture {
            Picture::Whole => Fit::Whole,
            Picture::Fill => Fit::Fill,
            Picture::Stretch => Fit::Stretch,
            Picture::Wide => Fit::Shape(16, 9),
            Picture::Old => Fit::Shape(4, 3),
        },
        device: c.audio_device.clone(),
        passthrough: c.passthrough.clone(),
        exclusive: c.exclusive_audio,
        speakers: c.speakers,
        even_volume: c.even_volume,
        audio_delay: c.audio_delay,
        subtitle_size: c.subtitle_size,
        subtitle_position: c.subtitle_position,
        subtitle_font: c.subtitle_font.clone(),
        subtitle_color: c.subtitle_color.clone(),
        subtitle_box: c.subtitle_box,
    }
}

/// How bright the scenery is with the page scrolled by `y`.
pub(crate) fn dimmed(y: f32) -> f32 {
    (1.0 - y / 420.0).clamp(0.16, 1.0)
}

/// The season to open a series on: the one with the next episode to watch.
fn first_season(d: &Detail) -> Option<String> {
    if let ItemKind::Season = d.item.kind {
        return Some(d.item.id.clone());
    }
    d.item
        .season_id
        .clone()
        .or_else(|| next_episode(&d.episodes)?.season_id.clone())
        .or_else(|| d.seasons.first().map(|s| s.id.clone()))
}

/// Where to carry on: a half-watched episode, else the first unseen one, else the very first.
pub(crate) fn next_episode(episodes: &[Item]) -> Option<&Item> {
    let regular = || episodes.iter().filter(|e| e.parent_index_number != Some(0));
    regular()
        .find(|e| e.progress() > 0.0)
        .or_else(|| {
            let seen = regular().enumerate().filter(|(_, e)| e.user_data.played).map(|(n, _)| n + 1).last();
            regular().skip(seen.unwrap_or(0)).find(|e| !e.user_data.played)
        })
        .or_else(|| regular().find(|e| !e.user_data.played))
        .or_else(|| episodes.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(n: i32, played: bool, percent: Option<f64>) -> Item {
        let user_data = UserData { played, played_percentage: percent, ..Default::default() };
        Item { id: n.to_string(), index_number: Some(n), parent_index_number: Some(1), user_data, ..Default::default() }
    }

    #[test]
    fn a_series_carries_on_where_it_was_left() {
        let next = |e: &[Item]| next_episode(e).map(|e| e.id.clone());
        assert_eq!(next(&[]), None);
        assert_eq!(next(&[episode(1, false, None), episode(2, false, None)]).unwrap(), "1");
        assert_eq!(next(&[episode(1, true, None), episode(2, false, None)]).unwrap(), "2");
        assert_eq!(next(&[episode(1, false, None), episode(2, true, None), episode(3, false, None)]).unwrap(), "3");
        assert_eq!(
            next(&[episode(1, true, None), episode(2, false, None), episode(3, false, Some(30.0))]).unwrap(),
            "3"
        );
        assert_eq!(next(&[episode(1, true, None), episode(2, true, None)]).unwrap(), "1");
    }
}
