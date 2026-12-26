//! The dashboard's pages.

use super::ask::when;
use super::form::{self, AREAS};
use super::{SECTIONS, Section, Thing};
use crate::icons::*;
use crate::lang::{count, tr, trf};
use crate::pages::{back_button, scroller};
use crate::parts::{self, Room, button, choices, section};
use crate::state::{Page, Ui};
use crate::theme::font;
use crate::trouble::reason;
use crate::{format, who};
use jellyvision_core::api::{Document, Package, Plugin, Repository, Task, Visitor};
use jellyvision_core::{Deed, Password, Seen, Topic};
use rune::{Cursor, El, Tx, col, el, icon, row, text};

/// How many lines of a log go into one piece.
const PIECE: usize = 20;

pub(crate) fn view(s: &Ui, room: Room) -> El {
    let t = &s.theme;
    let page = s.page();
    let title = match page {
        Page::Of(thing) => name_of(s, thing),
        _ => tr("Dashboard").to_owned(),
    };
    let head = row()
        .gap(16.0)
        .items_center()
        .children(back_button(s).filter(|_| matches!(page, Page::Of(_))))
        .child(text(title).font(font::PAGE).color(t.text).max_w(room.content() - 70.0).wrap());
    let mut body = col().pl(room.left()).pr(room.gutter).pt(34.0).gap(18.0).child(head);
    if *page == Page::Office {
        body = body.child(choices(s, "office", tr("Dashboard"), &SECTIONS, s.office.section, |s, section, tx| {
            s.office.section = section;
            tx.scroll_to_instant(Page::Office.key(), 0.0, 0.0);
            s.load_office();
        }));
    }
    let topics = s.office.topics(page);
    let missing = topics.iter().find(|t| !s.office.seen.contains_key(t));
    let parts = match (missing, page) {
        (Some(topic), _) => vec![match s.office.failed.get(topic) {
            Some(e) => parts::empty(s, tr("This can't be shown"), &reason(e)),
            None => text(tr("Loading")).font(font::BODY).color(t.soft),
        }],
        (None, Page::Of(thing)) => of(s, room, thing),
        (None, _) => office(s, room),
    };
    let bar = match page {
        Page::Of(thing) => form::save_bar(s, room, thing),
        _ => None,
    };
    let below = if bar.is_some() { 80.0 } else { 0.0 };
    let page = scroller(s, room, page.key()).child(body.children(parts)).child(el().h(room.foot() + below));
    el().key(format!("office-{}", s.page().key())).w_full().h_full().child(page).children(bar)
}

fn office(s: &Ui, room: Room) -> Vec<El> {
    let seen = s.office.topics(&Page::Office).first().and_then(|t| s.office.seen.get(t));
    let quiet = |what: &str| text(what.to_owned()).font(font::BODY).color(s.theme.soft).wrap();
    match (s.office.section, seen) {
        (Section::Settings, _) => AREAS
            .iter()
            .map(|a| {
                let key = format!("area-{}", if a.part.is_empty() { "general" } else { a.part });
                entry(s, room, &key, tr(a.name), tr(a.about), Some(Thing::Area(a.part.into())), vec![])
            })
            .collect(),
        (_, Some(Seen::Overview(now))) => overview(s, room, now),
        (_, Some(Seen::Users(users, ..))) => {
            let new = button(s, "user-add", Some(&PERSON), tr("New user"), false).on_press(new_user);
            [row().child(new)].into_iter().chain(users.iter().map(|u| user_line(s, room, u))).collect()
        }
        (_, Some(Seen::Libraries(all))) => {
            let top = row()
                .gap(10.0)
                .flex_wrap()
                .child(button(s, "library-add", None, tr("New library"), false).on_press(Ui::new_library))
                .child(scan_all(s));
            let lines = all.iter().map(|l| {
                let kind = tr(form::kind_name(l.collection_type.as_deref())).to_owned();
                let folders = l.locations.join(", ");
                let scan = l.refresh_progress.map(|p| trf!("Looking for new files: {n} %", n = p.round()));
                let about = [Some(kind), Some(folders), scan].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                let page = Thing::Library(l.item_id.clone());
                entry(s, room, &format!("library-{}", l.item_id), &l.name, &about, Some(page), vec![])
            });
            [top].into_iter().chain(lines).collect()
        }
        (_, Some(Seen::Tasks(all))) => {
            let mut out: Vec<El> = Vec::new();
            for group in all.chunk_by(|a, b| a.category == b.category) {
                out.push(section(s, &group[0].category, group.iter().map(|x| task_line(s, room, x))));
            }
            out
        }
        (_, Some(Seen::Plugins(all))) => {
            let more = button(s, "packages", None, tr("Get plugins"), false)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.open(Page::Of(Thing::Packages), tx));
            let lines = all.iter().map(|p| {
                let about = [p.version.clone(), state_of(p), p.description.clone()];
                let about = about.into_iter().filter(|a| !a.is_empty()).collect::<Vec<_>>().join("  ·  ");
                entry(s, room, &format!("plugin-{}", p.id), &p.name, &about, Some(Thing::Plugin(p.id.clone())), vec![])
            });
            [row().child(more)].into_iter().chain(lines).collect()
        }
        (_, Some(Seen::Devices(all))) => all
            .iter()
            .enumerate()
            .map(|(n, d)| {
                let name = d.custom_name.as_ref().filter(|n| !n.is_empty()).unwrap_or(&d.name).clone();
                let app = format!("{} {}", d.app_name, d.app_version);
                let about = [app, d.last_user_name.clone(), format::when(&d.date_last_activity)];
                let about = about.into_iter().filter(|a| !a.trim().is_empty()).collect::<Vec<_>>().join("  ·  ");
                let (id, old) = (d.id.clone(), name.clone());
                let rename =
                    small(s, &format!("device-name-{n}"), tr("Rename")).on_press(move |s: &mut Ui, tx: &mut Tx| {
                        let id = id.clone();
                        s.ask_for((tr("Name of the device").into(), String::new()), &old, tx, move |s, name, _| {
                            s.act_on(Deed::RenameDevice(id.clone(), name.to_owned()));
                            Ok(())
                        });
                    });
                let (id, gone) = (d.id.clone(), name.clone());
                let remove =
                    small(s, &format!("device-remove-{n}"), tr("Remove")).on_press(move |s: &mut Ui, tx: &mut Tx| {
                        let title = trf!("Remove {name}?", name = gone);
                        let about = tr("Whoever uses it has to sign in again.");
                        s.make_sure(title, about, tr("Remove"), Deed::RemoveDevice(id.clone()), tx);
                    });
                entry(s, room, &format!("device-{n}"), &name, &about, None, vec![rename, remove])
            })
            .collect(),
        (_, Some(Seen::Keys(all))) => {
            let new = button(s, "key-add", None, tr("New key"), false).on_press(|s: &mut Ui, tx: &mut Tx| {
                let about = tr("What is it for? Another program can then use the server without a password.");
                s.ask_for((tr("New key").into(), about.into()), "", tx, |s, name, _| {
                    if name.is_empty() {
                        return Err(tr("It needs a name.").into());
                    }
                    s.act_on(Deed::AddKey(name.to_owned()));
                    Ok(())
                });
            });
            let about = quiet(tr(
                "A key lets another program use the server, with every right there is. Keep them to yourself.",
            ));
            let lines = all.iter().enumerate().map(|(n, k)| {
                // To be selected and copied.
                let key =
                    text(k.access_token.clone()).font(font::META.mono()).color(s.theme.faint).selectable(true).wrap();
                let (gone, name) = (k.access_token.clone(), k.app_name.clone());
                let remove =
                    small(s, &format!("key-remove-{n}"), tr("Remove")).on_press(move |s: &mut Ui, tx: &mut Tx| {
                        let title = trf!("Remove the key for {name}?", name = name);
                        let about = tr("The program that uses it can't get in any more.");
                        s.make_sure(title, about, tr("Remove"), Deed::RemoveKey(Password(gone.clone())), tx);
                    });
                let made = format::when(&k.date_created);
                col()
                    .gap(2.0)
                    .child(entry(s, room, &format!("key-{n}"), &k.app_name, &made, None, vec![remove]))
                    .child(key.pl(16.0))
            });
            [about, row().child(new)].into_iter().chain(lines).collect()
        }
        (_, Some(Seen::Activity(all))) => {
            let lines = all.iter().map(|e| {
                let bad = matches!(e.severity.as_str(), "Error" | "Critical" | "Warning");
                let more = e.short_overview.clone().filter(|o| !o.is_empty());
                let about = [Some(format::when(&e.date)), more].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                // To be moved through without a mouse.
                let line = entry(s, room, &format!("activity-{}", e.id), &e.name, &about, None, vec![]).focusable(true);
                if bad { line.border(1.0, s.theme.accent) } else { line }
            });
            lines.collect()
        }
        (_, Some(Seen::Logs(all))) => all
            .iter()
            .map(|l| {
                let about = format!("{}  ·  {}", format::when(&l.date_modified), format::size(l.size));
                entry(s, room, &format!("log-{}", l.name), &l.name, &about, Some(Thing::Log(l.name.clone())), vec![])
            })
            .collect(),
        _ => vec![],
    }
}

fn of(s: &Ui, room: Room, thing: &Thing) -> Vec<El> {
    let t = &s.theme;
    let quiet = |what: &str| text(what.to_owned()).font(font::BODY).color(t.soft).wrap().max_w(720.0);
    let gone = || vec![quiet(tr("The server no longer has it."))];
    match thing {
        Thing::User(id) => {
            let Some(user) = s.office.user(id) else { return gone() };
            let mut out = vec![user_head(s, room, id, user)];
            out.extend(form::groups(s, room, thing));
            out
        }
        Thing::Library(id) => {
            let Some(l) = s.office.shelf(id) else { return gone() };
            let (name, scan) = (l.name.clone(), id.clone());
            let rename = button(s, "library-rename", None, tr("Rename"), false).on_press({
                let name = name.clone();
                move |s: &mut Ui, tx: &mut Tx| {
                    let old = name.clone();
                    s.ask_for((tr("Name of the library").into(), String::new()), &name, tx, move |s, to, _| {
                        if to.is_empty() {
                            return Err(tr("It needs a name.").into());
                        }
                        if to != old {
                            s.act_on(Deed::RenameLibrary { name: old.clone(), to: to.to_owned() });
                        }
                        Ok(())
                    });
                }
            });
            let look = button(s, "library-scan", None, tr("Look for new files"), false)
                .on_press(move |s: &mut Ui| s.act_on(Deed::Scan(scan.clone())));
            let remove = button(s, "library-remove", None, tr("Remove"), false).on_press({
                let name = name.clone();
                move |s: &mut Ui, tx: &mut Tx| {
                    let title = trf!("Remove the library {name}?", name = name);
                    let about = tr("The files stay where they are. What people have watched in it may be forgotten.");
                    s.make_sure(title, about, tr("Remove"), Deed::RemoveLibrary(name.clone()), tx);
                }
            });
            let folders = l.locations.iter().enumerate().map(|(n, path)| {
                let (library, gone) = (name.clone(), path.clone());
                let remove =
                    small(s, &format!("folder-remove-{n}"), tr("Remove")).on_press(move |s: &mut Ui, tx: &mut Tx| {
                        let title = trf!("Take {folder} out of the library?", folder = gone);
                        let deed = Deed::RemoveFolder { library: library.clone(), path: gone.clone() };
                        s.make_sure(title, tr("The files stay where they are."), tr("Take out"), deed, tx);
                    });
                entry(s, room, &format!("folder-of-{n}"), path, "", None, vec![remove])
            });
            let add = button(s, "folder-add", None, tr("Add a folder"), false).on_press({
                let name = name.clone();
                move |s: &mut Ui, tx: &mut Tx| {
                    let library = name.clone();
                    s.pick_folder(tx, move |s, path| s.act_on(Deed::AddFolder { library: library.clone(), path }));
                }
            });
            let folders = folders.chain([row().child(add)]);
            let mut out = vec![
                quiet(tr(form::kind_name(l.collection_type.as_deref()))),
                row().gap(10.0).flex_wrap().child(look).child(rename).child(remove),
                section(s, tr("Folders"), folders),
            ];
            out.extend(form::groups(s, room, thing));
            out
        }
        Thing::Task(id) => {
            let Some(Seen::Tasks(all)) = s.office.seen.get(&Topic::Tasks) else { return gone() };
            all.iter().find(|x| x.id == *id).map_or_else(gone, |x| task(s, room, x))
        }
        Thing::Log(name) => {
            let Some(Seen::Log(lines)) = s.office.seen.get(&Topic::Log(name.clone())) else { return gone() };
            // The newest first, and in pieces to move through.
            let lines: Vec<&str> = lines.iter().rev().map(String::as_str).collect();
            let pieces = lines.chunks(PIECE).enumerate().map(|(n, piece)| {
                text(piece.join("\n"))
                    .key(format!("piece-{n}"))
                    .font(font::META.mono().lh(19.0))
                    .color(t.soft)
                    .wrap()
                    .selectable(true)
                    .focusable(true)
                    .focus_ring(2.0, 5.0, t.accent)
            });
            [quiet(tr("The newest lines are at the top."))].into_iter().chain(pieces).collect()
        }
        Thing::Plugin(id) => plugin(s, room, id, thing),
        Thing::Packages => packages(s, room),
        Thing::Area(part) => {
            let area = AREAS.iter().find(|a| a.part == part);
            let mut out: Vec<El> = area.map(|a| quiet(tr(a.about))).into_iter().collect();
            if area.is_some_and(|a| a.restart) {
                out.push(quiet(tr(
                    "Changes count from the server's next start. A wrong one can keep everybody out, you too.",
                )));
            }
            out.extend(form::groups(s, room, thing));
            if part == "livetv" {
                out.extend(television(s, room, thing));
            }
            out
        }
    }
}

fn name_of(s: &Ui, thing: &Thing) -> String {
    match thing {
        Thing::User(id) => s.office.user(id).and_then(|u| u["Name"].as_str()).unwrap_or_default().to_owned(),
        Thing::Library(id) => s.office.shelf(id).map(|l| l.name.clone()).unwrap_or_default(),
        Thing::Task(id) => match s.office.seen.get(&Topic::Tasks) {
            Some(Seen::Tasks(all)) => all.iter().find(|x| x.id == *id).map(|x| x.name.clone()).unwrap_or_default(),
            _ => String::new(),
        },
        Thing::Plugin(id) => known_plugin(s, id).map(|p| p.name.clone()).unwrap_or_default(),
        Thing::Log(name) => name.clone(),
        Thing::Packages => tr("Get plugins").into(),
        Thing::Area(part) => AREAS.iter().find(|a| a.part == part).map(|a| tr(a.name).to_owned()).unwrap_or_default(),
    }
}

/// One thing in a list: what it is, more about it, and what can be done with it.
fn entry(s: &Ui, room: Room, key: &str, title: &str, about: &str, to: Option<Thing>, actions: Vec<El>) -> El {
    let t = &s.theme;
    // Buttons go below where there is no room beside.
    let below = room.w < 760.0 && !actions.is_empty();
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(text(title.to_owned()).font(font::BUTTON).color(t.text).wrap())
        .children((!about.is_empty()).then(|| text(about.to_owned()).font(font::META).color(t.faint).wrap()));
    let words = if below { words.w_full() } else { words };
    let line = if below { col() } else { row().items_center() };
    let line = line
        .key(key.to_owned())
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(14.0)
        .radius(14.0)
        .fill(t.text.alpha(0.05))
        .child(words);
    let line = match to {
        Some(thing) => line
            .role("button")
            .label(title.to_owned())
            .hover(t.text.alpha(0.07))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Of(thing.clone()), tx))
            .child(icon(&RIGHT, 18.0).color(t.faint)),
        None => line,
    };
    let has = !actions.is_empty();
    line.children(has.then(|| row().gap(8.0).flex_wrap().children(actions)))
}

fn small(s: &Ui, key: &str, label: &str) -> El {
    button(s, key, None, label, false).h(38.0).px(15.0).radius(19.0)
}

// ---- Overview ----

fn overview(s: &Ui, room: Room, now: &jellyvision_core::Overview) -> Vec<El> {
    let t = &s.theme;
    let about = trf!("{name}, Jellyfin {version}", name = now.info.server_name, version = now.info.version);
    let mut out = vec![text(about).font(font::BODY).color(t.soft)];
    if now.info.has_pending_restart {
        out.push(
            text(tr("The server has to be restarted for some changes to count."))
                .font(font::BODY)
                .color(t.accent)
                .wrap(),
        );
    }
    let restart = button(s, "server-restart", None, tr("Restart"), false).on_press(|s: &mut Ui, tx: &mut Tx| {
        let about = tr("Everybody who is watching something is interrupted. It takes a minute or so.");
        s.make_sure(tr("Restart the server?").into(), about, tr("Restart"), Deed::Restart, tx);
    });
    let stop = button(s, "server-stop", None, tr("Shut down"), false).on_press(|s: &mut Ui, tx: &mut Tx| {
        let about =
            tr("Nobody can use it until somebody starts it again, on the computer it runs on. This app can't do that.");
        s.make_sure(tr("Shut the server down?").into(), about, tr("Shut down"), Deed::ShutDown, tx);
    });
    out.push(row().gap(10.0).flex_wrap().child(scan_all(s)).child(restart).child(stop));

    let c = &now.counts;
    let counts = [
        (c.movie_count, tr("Films")),
        (c.series_count, tr("Series")),
        (c.episode_count, tr("Episodes")),
        (c.album_count, tr("Albums")),
        (c.song_count, tr("Songs")),
        (c.music_video_count, tr("Music videos")),
        (c.book_count, tr("Books")),
    ];
    out.push(row().gap(28.0).flex_wrap().mt(6.0).children(counts.iter().filter(|c| c.0 > 0).map(|(n, what)| {
        col()
            .gap(1.0)
            .child(text(n.to_string()).font(font::PAGE).color(t.text))
            .child(text((*what).to_owned()).font(font::META).color(t.faint))
    })));

    if !now.tasks.is_empty() {
        out.push(section(s, tr("At work"), now.tasks.iter().map(|x| task_line(s, room, x))));
    }
    let visitors: Vec<El> = now.visitors.iter().enumerate().map(|(n, v)| visitor(s, room, n, v)).collect();
    let visitors = if visitors.is_empty() {
        vec![text(tr("Nobody is connected.")).font(font::BODY).color(t.soft)]
    } else {
        visitors
    };
    out.push(section(s, tr("Connected now"), visitors));
    out
}

fn scan_all(s: &Ui) -> El {
    button(s, "scan-all", None, tr("Look for new files"), false).on_press(|s: &mut Ui| s.act_on(Deed::ScanAll))
}

fn visitor(s: &Ui, room: Room, n: usize, v: &Visitor) -> El {
    let who = v.user_name.clone().unwrap_or_else(|| tr("Not signed in").into());
    let title = format!("{who}  ·  {}", v.device_name);
    let mut about = vec![v.client.clone().unwrap_or_default()];
    if let Some(item) = &v.now_playing_item {
        let name = match format::episode_number(item) {
            Some(number) => format!("{} {number}", format::title(item)),
            None => format::title(item).to_owned(),
        };
        let at = v.play_state.position_ticks.map(|p| format::clock(p as f64 / 1e7));
        let of = item.runtime_seconds().map(format::clock);
        about.push(name);
        about.push(match (at, of) {
            (Some(at), Some(of)) => format!("{at} / {of}"),
            _ => String::new(),
        });
        if v.play_state.is_paused {
            about.push(tr("Paused").into());
        }
        about.push(match &v.transcoding_info {
            Some(c) => {
                let codec = |c: &Option<String>| c.clone().unwrap_or_default().to_uppercase();
                let speed = c.bitrate.map(|b| format::bitrate(b as f64)).unwrap_or_default();
                let what = match (c.is_video_direct, c.is_audio_direct) {
                    (true, true) => tr("Repacked").to_owned(),
                    (true, false) => trf!("Sound converted to {codec}", codec = codec(&c.audio_codec)),
                    _ => trf!("Video converted to {codec}", codec = codec(&c.video_codec)),
                };
                format!("{what} {speed}").trim().to_owned()
            }
            None => tr("As it is").into(),
        });
    }
    about.retain(|a| !a.is_empty());
    let mut actions = Vec::new();
    if v.supports_media_control {
        let (id, name) = (v.id.clone(), v.device_name.clone());
        actions.push(small(s, &format!("visitor-message-{n}"), tr("Send a message")).on_press(
            move |s: &mut Ui, tx: &mut Tx| {
                let id = id.clone();
                let title = trf!("Message to {name}", name = name);
                s.ask_for(
                    (title, tr("It shows up on that screen for a few seconds.").into()),
                    "",
                    tx,
                    move |s, text, _| {
                        if text.is_empty() {
                            return Err(tr("There is nothing to send.").into());
                        }
                        let header = s.account.as_ref().map(|a| a.user_name.clone()).unwrap_or_default();
                        s.act_on(Deed::Message { session: id.clone(), header, text: text.to_owned() });
                        Ok(())
                    },
                );
            },
        ));
        if v.now_playing_item.is_some() {
            let id = v.id.clone();
            actions.push(
                small(s, &format!("visitor-stop-{n}"), tr("Stop playback"))
                    .on_press(move |s: &mut Ui| s.act_on(Deed::Stop(id.clone()))),
            );
        }
    }
    entry(s, room, &format!("visitor-{n}"), &title, &about.join("  ·  "), None, actions)
}

// ---- Users ----

fn new_user(s: &mut Ui, tx: &mut Tx) {
    s.ask_for((tr("New user").into(), tr("The name to sign in with.").into()), "", tx, |s, name, tx| {
        if name.is_empty() {
            return Err(tr("It needs a name.").into());
        }
        if s.office.users().iter().any(|u| u["Name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))) {
            return Err(tr("Somebody has this name already.").into());
        }
        let name = name.to_owned();
        let about = tr("Without one, the name is enough to sign in.");
        s.ask_secret((trf!("Password for {name}", name = name), about.into()), tx, move |s, password, _| {
            s.act_on(Deed::AddUser(name.clone(), Password(password.to_owned())));
            Ok(())
        });
        Ok(())
    });
}

fn user_line(s: &Ui, room: Room, u: &Document) -> El {
    let word = |at: &str| u[at].as_str().unwrap_or_default();
    let (id, name) = (word("Id"), word("Name"));
    let policy = &u["Policy"];
    let seen = Some(word("LastActivityDate")).filter(|d| !d.is_empty()).map(format::when);
    let about = [
        (policy["IsAdministrator"] == true).then(|| tr("Runs the server").to_owned()),
        (policy["IsDisabled"] == true).then(|| tr("Locked").to_owned()),
        Some(seen.map_or(tr("Never signed in").to_owned(), |date| trf!("Last seen {date}", date = date))),
        (u["HasPassword"] == false).then(|| tr("No password").to_owned()),
    ];
    let about = about.into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    let face = who::face(s, id, u["PrimaryImageTag"].as_str(), name, 40.0);
    let line = entry(s, room, &format!("user-{id}"), name, &about, Some(Thing::User(id.to_owned())), vec![]);
    row().w_full().gap(12.0).items_center().child(face).child(line.grow(1.0).min_w(0.0))
}

fn user_head(s: &Ui, room: Room, id: &str, user: &Document) -> El {
    let name = user["Name"].as_str().unwrap_or_default().to_owned();
    let own = s.account.as_ref().is_some_and(|a| a.user_id == id);
    let rename = {
        let (id, whole, name) = (id.to_owned(), user.clone(), name.clone());
        button(s, "user-rename", None, tr("Rename"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
            let (id, whole) = (id.clone(), whole.clone());
            s.ask_for((tr("The name to sign in with").into(), String::new()), &name, tx, move |s, to, _| {
                if to.is_empty() {
                    return Err(tr("It needs a name.").into());
                }
                let mut whole = whole.clone();
                whole["Name"] = to.into();
                s.act_on(Deed::SaveUser(id.clone(), whole));
                Ok(())
            });
        })
    };
    let password = {
        let (id, name) = (id.to_owned(), name.clone());
        button(s, "user-password", None, tr("Change the password"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
            let id = id.clone();
            let about = tr("Without one, the name is enough to sign in. Other devices have to sign in again.");
            s.ask_secret((trf!("New password for {name}", name = name), about.into()), tx, move |s, password, _| {
                s.act_on(Deed::SetPassword(id.clone(), Password(password.to_owned())));
                Ok(())
            });
        })
    };
    let remove = (!own).then(|| {
        let (id, name) = (id.to_owned(), name.clone());
        button(s, "user-remove", None, tr("Remove"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
            let title = trf!("Remove {name}?", name = name);
            let about = tr(
                "What they have watched, and their favourites and playlists, are gone with them. It can't be undone.",
            );
            s.make_sure(title, about, tr("Remove"), Deed::RemoveUser(id.clone()), tx);
        })
    });
    let face = who::face(s, id, user["PrimaryImageTag"].as_str(), &name, 64.0);
    let buttons =
        row().gap(10.0).flex_wrap().max_w(room.content() - 82.0).child(rename).child(password).children(remove);
    row().gap(18.0).items_center().child(face).child(buttons)
}

// ---- Tasks ----

/// What a task is doing, or did last.
fn state(x: &Task) -> String {
    if x.is_running() {
        return match x.current_progress_percentage {
            Some(p) => trf!("Running: {n} %", n = p.round()),
            None => tr("Running").into(),
        };
    }
    if x.state == "Cancelling" {
        return tr("Stopping").into();
    }
    match &x.last_execution_result {
        None => tr("Never ran").into(),
        Some(last) => {
            let when = format::when(&last.end_time_utc);
            match last.status.as_str() {
                "Failed" => trf!("Failed {when}", when = when),
                "Cancelled" | "Aborted" => trf!("Stopped {when}", when = when),
                _ => trf!("Done {when}", when = when),
            }
        }
    }
}

fn run(s: &Ui, key: &str, x: &Task) -> El {
    let (id, on) = (x.id.clone(), !x.is_running());
    small(s, key, if on { tr("Run now") } else { tr("Stop") })
        .on_press(move |s: &mut Ui| s.act_on(Deed::RunTask(id.clone(), on)))
}

fn task_line(s: &Ui, room: Room, x: &Task) -> El {
    // Two things to press side by side, so that neither is inside the other.
    let line = entry(s, room, &format!("task-{}", x.id), &x.name, &state(x), Some(Thing::Task(x.id.clone())), vec![]);
    row().w_full().gap(10.0).items_center().child(line.grow(1.0).min_w(0.0)).child(run(s, &format!("run-{}", x.id), x))
}

fn task(s: &Ui, room: Room, x: &Task) -> Vec<El> {
    let t = &s.theme;
    let mut out = vec![text(x.description.clone()).font(font::BODY).color(t.soft).wrap().max_w(720.0)];
    let mut now = row().gap(14.0).items_center().child(run(s, "task-run", x));
    now = now.child(text(state(x)).font(font::BODY).color(t.text));
    out.push(now);
    if let Some(p) = x.current_progress_percentage.filter(|_| x.is_running()) {
        let w = room.content().min(480.0);
        let done = (p as f32 / 100.0).clamp(0.0, 1.0);
        out.push(
            el().size(w, 5.0)
                .radius(2.5)
                .fill(t.text.alpha(0.14))
                .child(el().size((w * done).max(5.0), 5.0).radius(2.5).fill(t.accent)),
        );
    }
    if let Some(why) = x.last_execution_result.as_ref().and_then(|r| r.error_message.clone()) {
        out.push(text(why).font(font::META).color(t.accent).wrap().max_w(720.0));
    }
    let times = x.triggers.iter().enumerate().map(|(n, trigger)| {
        let (id, mut left) = (x.id.clone(), x.triggers.clone());
        left.remove(n);
        let remove = small(s, &format!("time-remove-{n}"), tr("Remove"))
            .on_press(move |s: &mut Ui| s.act_on(Deed::SetTriggers(id.clone(), left.clone())));
        entry(s, room, &format!("time-{n}"), &when(trigger), "", None, vec![remove])
    });
    let id = x.id.clone();
    let add = button(s, "time-new", None, tr("Add a time"), false)
        .on_press(move |s: &mut Ui, tx: &mut Tx| s.add_time(id.clone(), tx));
    out.push(section(s, tr("Starts by itself"), times.chain([row().child(add)])));
    out
}

// ---- Plugins ----

fn known_plugin<'a>(s: &'a Ui, id: &str) -> Option<&'a Plugin> {
    let Some(Seen::Plugins(all)) = s.office.seen.get(&Topic::Plugins) else { return None };
    all.iter().find(|p| p.id == *id)
}

fn state_of(p: &Plugin) -> String {
    match p.status.as_str() {
        "Active" => String::new(),
        "Disabled" => tr("Off").into(),
        "Restart" => tr("Starts working once the server has been restarted").into(),
        "Deleted" => tr("Goes away once the server has been restarted").into(),
        "Superseded" | "Superceded" => tr("Replaced by a newer version").into(),
        "NotSupported" => tr("Not made for this version of the server").into(),
        "Malfunctioned" => tr("Doesn't work").into(),
        other => other.to_owned(),
    }
}

fn plugin(s: &Ui, room: Room, id: &str, thing: &Thing) -> Vec<El> {
    let t = &s.theme;
    let quiet = |what: String| text(what).font(font::BODY).color(t.soft).wrap().max_w(720.0);
    let Some(p) = known_plugin(s, id) else { return vec![quiet(tr("The server no longer has it.").into())] };
    let facts = [trf!("Version {version}", version = p.version), state_of(p)];
    let facts = facts.into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join("  ·  ");
    let on = p.status != "Disabled";
    let (id, version, name) = (p.id.clone(), p.version.clone(), p.name.clone());
    let mut buttons = row().gap(10.0).flex_wrap();
    if p.can_uninstall && p.status != "Deleted" {
        let what = if on { tr("Turn off") } else { tr("Turn on") };
        let (turned, which) = (id.clone(), version.clone());
        buttons = buttons
            .child(button(s, "plugin-turn", None, what, false).on_press(move |s: &mut Ui| {
                s.act_on(Deed::EnablePlugin { id: turned.clone(), version: which.clone(), on: !on });
            }))
            .child(button(s, "plugin-remove", None, tr("Remove"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
                let title = trf!("Remove {name}?", name = name);
                let about = tr("It goes away once the server has been restarted.");
                let deed = Deed::RemovePlugin { id: id.clone(), version: version.clone() };
                s.make_sure(title, about, tr("Remove"), deed, tx);
            }));
    }
    let mut out = vec![text(facts).font(font::META).color(t.faint), quiet(p.description.clone()), buttons];
    let Some(all) = s.office.document(thing) else { return out };
    let (fields, left) = form::guessed(all);
    let lines: Vec<El> = fields.iter().filter_map(|f| form::line(s, room, thing, f)).collect();
    if !lines.is_empty() {
        out.push(section(s, tr("Settings"), lines));
        out.push(quiet(tr("The plugin names these itself, so they are shown as it has them.").into()));
    }
    if left > 0 {
        out.push(quiet(count(
            "One more setting can only be changed on the server's own page in a browser.",
            "{n} more settings can only be changed on the server's own page in a browser.",
            left,
        )));
    }
    out
}

fn packages(s: &Ui, room: Room) -> Vec<El> {
    let Some(Seen::Packages(all, from)) = s.office.seen.get(&Topic::Packages) else { return vec![] };
    let sources = from.iter().enumerate().map(|(n, r)| {
        let mut left = from.clone();
        left.remove(n);
        let name = r.name.clone();
        let remove = small(s, &format!("source-remove-{n}"), tr("Remove")).on_press(move |s: &mut Ui, tx: &mut Tx| {
            let title = trf!("Remove {name}?", name = name);
            let about = tr("Plugins from there stay, and are no longer updated.");
            s.make_sure(title, about, tr("Remove"), Deed::SaveRepositories(left.clone()), tx);
        });
        let mut turned = from.clone();
        turned[n].enabled = !r.enabled;
        let turn = small(s, &format!("source-turn-{n}"), if r.enabled { tr("Turn off") } else { tr("Turn on") })
            .on_press(move |s: &mut Ui| s.act_on(Deed::SaveRepositories(turned.clone())));
        entry(s, room, &format!("source-{n}"), &r.name, &r.url, None, vec![turn, remove])
    });
    let known = from.clone();
    let add = button(s, "source-add", None, tr("Add a source"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
        let about =
            tr("The address of its manifest. Plugins can do anything on the server: only add sources you trust.");
        let known = known.clone();
        s.ask_for((tr("Another source for plugins").into(), about.into()), "https://", tx, move |s, url, _| {
            let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).filter(|h| !h.is_empty());
            let Some(host) = host.filter(|_| url.starts_with("http")) else {
                return Err(tr("That isn't a valid address.").into());
            };
            let mut all = known.clone();
            all.push(Repository { name: host.to_owned(), url: url.to_owned(), enabled: true });
            s.act_on(Deed::SaveRepositories(all));
            Ok(())
        });
    });
    let mut out: Vec<El> = Vec::new();
    for group in all.chunk_by(|a, b| a.category == b.category) {
        out.push(section(s, &group[0].category, group.iter().map(|p| package(s, room, p))));
    }
    out.push(section(s, tr("Where they come from"), sources.chain([row().child(add)])));
    out
}

fn package(s: &Ui, room: Room, p: &Package) -> El {
    let newest = &p.versions[0];
    let has = known_plugin(s, &p.guid);
    let about = if p.overview.is_empty() { &p.description } else { &p.overview };
    let facts = [about.clone(), newest.version.clone(), p.owner.clone(), newest.repository_name.clone()];
    let facts = facts.into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join("  ·  ");
    let what = match has {
        Some(h) if !newer(&newest.version, &h.version) => None,
        Some(_) => Some(trf!("Update to {version}", version = newest.version)),
        None => Some(tr("Install").to_owned()),
    };
    let action = match what {
        None => text(tr("Installed")).font(font::META).color(s.theme.faint),
        Some(what) => {
            let (name, id, version) = (p.name.clone(), p.guid.clone(), newest.clone());
            small(s, &format!("install-{}", p.guid), &what).on_press(move |s: &mut Ui, tx: &mut Tx| {
                let title = trf!("Install {name} {version}?", name = name, version = version.version);
                let about = trf!(
                    "It comes from {source}. Plugins can do anything on the server.",
                    source = version.repository_name
                );
                let deed = Deed::Install { name: name.clone(), id: id.clone(), version: version.clone() };
                s.make_sure(title, &about, tr("Install"), deed, tx);
            })
        }
    };
    entry(s, room, &format!("package-{}", p.guid), &p.name, &facts, None, vec![action])
}

fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a) > parts(b)
}

// ---- Television ----

fn television(s: &Ui, room: Room, thing: &Thing) -> Vec<El> {
    let Some(all) = s.office.document(thing) else { return vec![] };
    let list = |at: &str| all[at].as_array().cloned().unwrap_or_default();
    let line = |key: &str, n: usize, from: &Document, where_: &str, deed: fn(String) -> Deed| {
        let id = from["Id"].as_str().unwrap_or_default().to_owned();
        let address = from[where_].as_str().unwrap_or_default().to_owned();
        let title = address.clone();
        let remove = small(s, &format!("{key}-remove-{n}"), tr("Remove")).on_press(move |s: &mut Ui, tx: &mut Tx| {
            let title = trf!("Remove {name}?", name = title);
            s.make_sure(title, tr("Its channels go with it."), tr("Remove"), deed(id.clone()), tx);
        });
        let name = if address.is_empty() { from["Type"].as_str().unwrap_or_default().to_owned() } else { address };
        entry(s, room, &format!("{key}-{n}"), &name, from["Type"].as_str().unwrap_or_default(), None, vec![remove])
    };
    let add = |key: &str, label: &str, about: &'static str, deed: fn(String) -> Deed| {
        let title = label.to_owned();
        button(s, key, None, label, false).on_press(move |s: &mut Ui, tx: &mut Tx| {
            s.ask_for((title.clone(), tr(about).into()), "", tx, move |s, address, _| {
                if address.is_empty() {
                    return Err(tr("It needs an address.").into());
                }
                s.act_on(deed(address.to_owned()));
                Ok(())
            });
        })
    };
    let tuners = list("TunerHosts");
    let mut lines: Vec<El> =
        tuners.iter().enumerate().map(|(n, x)| line("tuner", n, x, "Url", Deed::RemoveTuner)).collect();
    let playlist =
        crate::lang::later("The address of a list of channels in the M3U format, or its path on the server.");
    let box_ = crate::lang::later("Its address in the home network.");
    lines.push(
        row()
            .gap(10.0)
            .flex_wrap()
            .child(add("tuner-m3u", tr("Add an M3U list"), playlist, |address| Deed::AddTuner {
                kind: "m3u".into(),
                address,
            }))
            .child(add("tuner-hdhr", tr("Add an HDHomeRun"), box_, |address| Deed::AddTuner {
                kind: "hdhomerun".into(),
                address,
            })),
    );
    let guides = list("ListingProviders");
    let mut from: Vec<El> =
        guides.iter().enumerate().map(|(n, x)| line("listings", n, x, "Path", Deed::RemoveListings)).collect();
    let file = crate::lang::later("The address of a file in the XMLTV format, or its path on the server.");
    from.push(row().child(add("listings-add", tr("Add an XMLTV guide"), file, Deed::AddListings)));
    vec![section(s, tr("Tuners"), lines), section(s, tr("Where the guide comes from"), from)]
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(super::newer("10.2.0.0", "9.9.0.0") && super::newer("3.1", "3.0.9") && !super::newer("3.1.0", "3.1.0"));
    }
}
