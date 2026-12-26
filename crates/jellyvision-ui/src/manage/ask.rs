//! The dashboard's questions.

use super::Office;
use crate::lang::{later, tr, trf};
use crate::parts::{self, Room, button, choices, dialog, dialog_list};
use crate::state::Ui;
use crate::theme::font;
use crate::typing::{Field, opener, ways_out};
use jellyvision_core::api::Trigger;
use jellyvision_core::{Command, Deed, Seen, Topic};
use rune::{Align, El, TextEdit, TextStyle, Tx, row, text, text_input};
use std::rc::Rc;

/// Takes what was typed, or says what is wrong with it.
type Take = Rc<dyn Fn(&mut Ui, &str, &mut Tx) -> Result<(), String>>;

/// A question that is answered with a line of text.
pub(super) struct Asking {
    title: String,
    about: String,
    pub edit: TextEdit,
    pub secret: bool,
    wrong: Option<String>,
    take: Take,
}

/// A last question before something that can't be taken back.
pub(super) struct Sure {
    title: String,
    about: String,
    yes: String,
    deed: Deed,
}

type Chosen = dyn Fn(&mut Ui, String);

/// Looking for a folder on the server.
pub(super) struct Picking {
    /// Its drives, without one.
    path: Option<String>,
    take: Rc<Chosen>,
}

/// A time for a task to start at.
pub(super) struct Timing {
    task: String,
    kind: When,
    day: usize,
    /// Since midnight.
    minutes: i64,
    hours: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Daily,
    Weekly,
    Every,
    Startup,
}

const WHENS: [(When, &str); 4] = [
    (When::Daily, later("Every day")),
    (When::Weekly, later("Every week")),
    (When::Every, later("Every few hours")),
    (When::Startup, later("When the server starts")),
];
/// The server's names for them, which are what is shown in English too.
pub(super) const DAYS: [&str; 7] = [
    later("Monday"),
    later("Tuesday"),
    later("Wednesday"),
    later("Thursday"),
    later("Friday"),
    later("Saturday"),
    later("Sunday"),
];
const HOURS: [(i64, &str); 7] = [(1, "1"), (2, "2"), (3, "3"), (6, "6"), (8, "8"), (12, "12"), (24, "24")];
const MINUTE: i64 = 60 * 10_000_000;

/// A library that is still being put together.
#[derive(Default)]
pub(super) struct Founding {
    name: String,
    kind: usize,
    folders: Vec<String>,
}

/// The server's name for a kind of library, and ours. Without one it takes anything.
pub(super) const KINDS: [(&str, &str); 8] = [
    ("movies", later("Films")),
    ("tvshows", later("Series")),
    ("music", later("Music")),
    ("homevideos", later("Home videos and photos")),
    ("books", later("Books")),
    ("musicvideos", later("Music videos")),
    ("boxsets", later("Collections")),
    ("", later("Films and series mixed")),
];

impl Ui {
    /// Asks for a line of text.
    pub(super) fn ask_for(
        &mut self,
        (title, about): (String, String),
        now: &str,
        tx: &mut Tx,
        take: impl Fn(&mut Ui, &str, &mut Tx) -> Result<(), String> + 'static,
    ) {
        let edit = TextEdit::new(now.to_owned());
        self.office.asking = Some(Asking { title, about, edit, secret: false, wrong: None, take: Rc::new(take) });
        tx.focus_when_shown("asked", false);
    }

    /// The same, for what nobody should read over a shoulder.
    pub(super) fn ask_secret(
        &mut self,
        what: (String, String),
        tx: &mut Tx,
        take: impl Fn(&mut Ui, &str, &mut Tx) -> Result<(), String> + 'static,
    ) {
        self.ask_for(what, "", tx, take);
        if let Some(a) = &mut self.office.asking {
            a.secret = true;
        }
    }

    pub(crate) fn asked(&mut self) -> Option<&mut TextEdit> {
        self.office.asking.as_mut().map(|a| &mut a.edit)
    }

    pub(crate) fn answer(&mut self, tx: &mut Tx) {
        // Out of the way first: the answer may lead to the next question.
        let Some(mut a) = self.office.asking.take() else { return };
        let said = if a.secret { a.edit.text.clone() } else { a.edit.text.trim().to_owned() };
        let take = a.take.clone();
        if let Err(wrong) = take(self, &said, tx) {
            a.wrong = Some(wrong);
            self.office.asking = Some(a);
        }
    }

    pub(super) fn make_sure(&mut self, title: String, about: &str, yes: &str, deed: Deed, tx: &mut Tx) {
        self.office.sure = Some(Sure { title, about: about.to_owned(), yes: yes.to_owned(), deed });
        tx.focus_when_shown("sure-no", tx.focus_visible());
    }

    pub(super) fn pick_folder(&mut self, tx: &mut Tx, take: impl Fn(&mut Ui, String) + 'static) {
        self.office.picking = Some(Picking { path: None, take: Rc::new(take) });
        self.look_into(None, tx);
    }

    fn look_into(&mut self, path: Option<String>, tx: &mut Tx) {
        self.engine.send(Command::Look(Topic::Folders(path.clone())));
        let start = if path.is_some() { "folder-use" } else { "folder-0" };
        if let Some(p) = &mut self.office.picking {
            p.path = path;
        }
        tx.scroll_to_instant("folders", 0.0, 0.0);
        tx.focus_when_shown(start, tx.focus_visible());
    }

    fn use_folder(&mut self, path: String) {
        if let Some(p) = self.office.picking.take() {
            (p.take)(self, path);
        }
    }

    pub(super) fn add_time(&mut self, task: String, tx: &mut Tx) {
        self.office.timing = Some(Timing { task, kind: When::Daily, day: 0, minutes: 3 * 60, hours: 12 });
        tx.focus_when_shown("time-add", tx.focus_visible());
    }

    fn time_set(&mut self) {
        let Some(t) = self.office.timing.take() else { return };
        let known = match self.office.seen.get(&Topic::Tasks) {
            Some(Seen::Tasks(all)) => all.iter().find(|x| x.id == t.task),
            _ => None,
        };
        let Some(known) = known else { return };
        let mut all = known.triggers.clone();
        let at = Some(t.minutes * MINUTE);
        all.push(match t.kind {
            When::Daily => Trigger { kind: "DailyTrigger".into(), time_of_day_ticks: at, ..Trigger::default() },
            When::Weekly => Trigger {
                kind: "WeeklyTrigger".into(),
                time_of_day_ticks: at,
                day_of_week: Some(DAYS[t.day].into()),
                ..Trigger::default()
            },
            When::Every => Trigger {
                kind: "IntervalTrigger".into(),
                interval_ticks: Some(t.hours * 60 * MINUTE),
                ..Trigger::default()
            },
            When::Startup => Trigger { kind: "StartupTrigger".into(), ..Trigger::default() },
        });
        self.act_on(Deed::SetTriggers(t.task, all));
    }

    pub(super) fn new_library(&mut self, tx: &mut Tx) {
        self.office.founding = Some(Founding::default());
        tx.focus_when_shown("library-name", tx.focus_visible());
    }

    fn found_library(&mut self) {
        let Some(f) = self.office.founding.take() else { return };
        let kind = KINDS[f.kind].0.to_owned();
        self.act_on(Deed::AddLibrary { name: f.name, kind, folders: f.folders });
    }
}

/// `Every day at 03:00`
pub(super) fn when(t: &Trigger) -> String {
    let minutes = t.time_of_day_ticks.unwrap_or(0) / MINUTE;
    let at = clock(minutes);
    match t.kind.as_str() {
        "DailyTrigger" => trf!("Every day at {time}", time = at),
        "WeeklyTrigger" => {
            let day = t.day_of_week.as_deref().unwrap_or_default();
            trf!("Every {day} at {time}", day = tr(day), time = at)
        }
        "IntervalTrigger" => {
            let minutes = t.interval_ticks.unwrap_or(0) / MINUTE;
            if minutes % 60 == 0 {
                crate::lang::count("Every hour", "Every {n} hours", (minutes / 60).max(0) as usize)
            } else {
                crate::lang::count("Every minute", "Every {n} minutes", minutes.max(0) as usize)
            }
        }
        "StartupTrigger" => tr("When the server starts").into(),
        // Something the server has learned since.
        other => other.to_owned(),
    }
}

fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// Whichever are open, the one on top last.
pub(crate) fn dialogs(s: &Ui, room: Room) -> Vec<El> {
    let Office { founding, timing, picking, sure, asking, .. } = &s.office;
    let all = [
        founding.as_ref().map(|f| found(s, room, f)),
        timing.as_ref().map(|t| time(s, room, t)),
        picking.as_ref().map(|p| pick(s, room, p)),
        sure.as_ref().map(|q| certain(s, room, q)),
        asking.as_ref().map(|a| question(s, room, a)),
    ];
    all.into_iter().flatten().collect()
}

fn question(s: &Ui, room: Room, a: &Asking) -> El {
    let t = &s.theme;
    let input = ways_out(text_input(&a.edit, TextStyle::new(16.0, 460.0)), Field::Asked)
        .key("asked")
        .label(a.title.clone())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .h(50.0)
        .px(15.0)
        .align_y(Align::Center)
        .radius(12.0)
        .fill(t.text.alpha(0.07))
        .border(1.0, t.line)
        .color(t.text)
        .on_edit(|s: &mut Ui| match &mut s.office.asking {
            Some(a) => &mut a.edit,
            // Typed into a dialog that has just closed.
            None => &mut s.query,
        })
        .on_submit(Ui::answer);
    let input = if a.secret { input.secure() } else { input };
    let about = (!a.about.is_empty()).then(|| text(a.about.clone()).font(font::BODY).color(t.soft).wrap());
    let wrong = a.wrong.clone().map(|w| text(w).font(font::META).color(t.accent).wrap().role("alert"));
    let buttons = row()
        .gap(10.0)
        .flex_wrap()
        .child(button(s, "asked-done", None, tr("Done"), true).on_press(Ui::answer))
        .child(button(s, "asked-cancel", None, tr("Cancel"), false).on_press(|s: &mut Ui| s.office.asking = None));
    let field = row().w_full().gap(8.0).items_center().child(input).child(opener(s, "asked", Field::Asked));
    let body = about.into_iter().chain([field]).chain(wrong).chain([buttons]);
    dialog(s, room, ("asking", &a.title), 480.0, |s| s.office.asking = None, body)
}

fn certain(s: &Ui, room: Room, q: &Sure) -> El {
    let t = &s.theme;
    let buttons = row()
        .gap(10.0)
        .flex_wrap()
        .child(button(s, "sure-yes", None, q.yes.clone(), true).on_press(|s: &mut Ui| {
            if let Some(q) = s.office.sure.take() {
                s.act_on(q.deed);
            }
        }))
        .child(button(s, "sure-no", None, tr("Cancel"), false).on_press(|s: &mut Ui| s.office.sure = None));
    let body = [text(q.about.clone()).font(font::BODY).color(t.soft).wrap(), buttons];
    dialog(s, room, ("sure", &q.title), 480.0, |s| s.office.sure = None, body)
}

/// The folder around this one. The server may run on Windows or on anything else.
fn around(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let at = trimmed.rfind(['/', '\\'])?;
    let (before, sign) = (&trimmed[..at], &trimmed[at..=at]);
    // `/media` is in `/`, and `C:\Media` in `C:\`.
    Some(if before.is_empty() || before.ends_with(':') { format!("{before}{sign}") } else { before.to_owned() })
}

fn pick(s: &Ui, room: Room, p: &Picking) -> El {
    let t = &s.theme;
    let topic = Topic::Folders(p.path.clone());
    let line = |key: String, name: String, to: Option<String>| {
        parts::option(s, key, name).on_press(move |s: &mut Ui, tx: &mut Tx| s.look_into(to.clone(), tx))
    };
    let up = p.path.as_ref().map(|path| line("folder-up".into(), tr("The folder around it").into(), around(path)));
    let quiet = |what: &str| text(what.to_owned()).font(font::BODY).color(t.soft).wrap();
    let inside = match (s.office.seen.get(&topic), s.office.failed.get(&topic)) {
        (_, Some(e)) => vec![quiet(&crate::trouble::reason(e))],
        (Some(Seen::Folders(all)), _) if all.is_empty() => vec![quiet(tr("There are no folders in it."))],
        (Some(Seen::Folders(all)), _) => {
            let one = |(n, f): (usize, &jellyvision_core::api::Folder)| {
                line(format!("folder-{n}"), f.name.clone(), Some(f.path.clone()))
            };
            all.iter().enumerate().map(one).collect()
        }
        _ => vec![quiet(tr("Loading"))],
    };
    let here = p.path.clone();
    let choose = here.map(|path| {
        button(s, "folder-use", None, tr("Use this folder"), true)
            .on_press(move |s: &mut Ui| s.use_folder(path.clone()))
    });
    let typed = p.path.clone().unwrap_or_default();
    let write = button(s, "folder-type", None, tr("Type the path"), false).on_press(move |s: &mut Ui, tx: &mut Tx| {
        let about = tr("As the server sees it, not this computer.");
        s.ask_for((tr("Folder on the server").into(), about.into()), &typed, tx, |s, path, _| {
            if path.is_empty() {
                return Err(tr("Type the path of a folder.").into());
            }
            s.use_folder(path.to_owned());
            Ok(())
        });
    });
    let shown = p.path.clone().unwrap_or_else(|| tr("The server's drives").into());
    let body = [
        text(shown).font(font::BODY).color(t.text).wrap(),
        dialog_list("folders", room, up.into_iter().chain(inside)),
        row().gap(10.0).flex_wrap().children(choose).child(write),
    ];
    dialog(s, room, ("picking", tr("Pick a folder")), 560.0, |s| s.office.picking = None, body)
}

fn time(s: &Ui, room: Room, now: &Timing) -> El {
    let t = &s.theme;
    let set = |s: &mut Ui, change: &dyn Fn(&mut Timing)| {
        if let Some(t) = &mut s.office.timing {
            change(t);
        }
    };
    let kind = choices(s, "time-kind", tr("When"), &WHENS, now.kind, move |s, kind, _| set(s, &|t| t.kind = kind));
    let days: Vec<(usize, &str)> = DAYS.iter().copied().enumerate().collect();
    let day = (now.kind == When::Weekly)
        .then(|| choices(s, "time-day", tr("Day"), &days, now.day, move |s, day, _| set(s, &|t| t.day = day)));
    let step = |key: &str, sign: &str, label: &str, by: i64| {
        let turn = move |s: &mut Ui| set(s, &|t| t.minutes = (t.minutes + by).rem_euclid(24 * 60));
        button(s, key, None, sign, false).label(label.to_owned()).on_press(turn)
    };
    let hour = matches!(now.kind, When::Daily | When::Weekly).then(|| {
        row()
            .gap(12.0)
            .items_center()
            .child(step("time-earlier", "−", tr("Earlier"), -30))
            .child(text(clock(now.minutes)).font(font::PAGE).color(t.text).key("time-shown"))
            .child(step("time-later", "+", tr("Later"), 30))
    });
    let every = (now.kind == When::Every)
        .then(|| choices(s, "time-hours", tr("Hours"), &HOURS, now.hours, move |s, n, _| set(s, &|t| t.hours = n)));
    let buttons = row()
        .gap(10.0)
        .child(button(s, "time-add", None, tr("Add"), true).on_press(Ui::time_set))
        .child(button(s, "time-cancel", None, tr("Cancel"), false).on_press(|s: &mut Ui| s.office.timing = None));
    let body = [Some(kind), day, hour, every, Some(buttons)].into_iter().flatten();
    dialog(s, room, ("timing", tr("Start it by itself")), 560.0, |s| s.office.timing = None, body)
}

fn found(s: &Ui, room: Room, f: &Founding) -> El {
    let t = &s.theme;
    let name = f.name.clone();
    let named = if name.is_empty() { tr("Give it a name").to_owned() } else { name.clone() };
    let name = button(s, "library-name", None, named, false).on_press(move |s: &mut Ui, tx: &mut Tx| {
        s.ask_for((tr("Name of the library").into(), String::new()), &name, tx, |s, name, tx| {
            if name.is_empty() {
                return Err(tr("It needs a name.").into());
            }
            if let Some(f) = &mut s.office.founding {
                f.name = name.to_owned();
            }
            tx.focus_when_shown("library-folder", tx.focus_visible());
            Ok(())
        });
    });
    let kinds: Vec<(usize, &str)> = KINDS.iter().map(|k| k.1).enumerate().collect();
    let kind = choices(s, "library-kind", tr("What is in it"), &kinds, f.kind, |s, kind, _| {
        if let Some(f) = &mut s.office.founding {
            f.kind = kind;
        }
    });
    let folders = f.folders.iter().enumerate().map(|(n, path)| {
        let words = text(path.clone()).font(font::BODY).color(t.text).grow(1.0).min_w(0.0).truncate();
        let remove = button(s, &format!("library-drop-{n}"), None, tr("Remove"), false).on_press(move |s: &mut Ui| {
            if let Some(f) = &mut s.office.founding {
                f.folders.remove(n);
            }
        });
        row().w_full().gap(10.0).items_center().child(words).child(remove)
    });
    let add = button(s, "library-folder", None, tr("Add a folder"), false).on_press(|s: &mut Ui, tx: &mut Tx| {
        s.pick_folder(tx, |s, path| {
            if let Some(f) = s.office.founding.as_mut().filter(|f| !f.folders.contains(&path)) {
                f.folders.push(path);
            }
        });
    });
    let ready = !f.name.is_empty() && !f.folders.is_empty();
    let create = if ready {
        button(s, "library-create", None, tr("Create the library"), true).on_press(Ui::found_library)
    } else {
        text(tr("It needs a name and at least one folder.")).font(font::META).color(t.faint).wrap()
    };
    let list = dialog_list(
        "library-parts",
        room,
        [row().child(name), kind].into_iter().chain(folders).chain([row().child(add)]),
    );
    let list = list.gap(16.0);
    dialog(s, room, ("founding", tr("New library")), 560.0, |s| s.office.founding = None, [list, row().child(create)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_in_other_folders() {
        assert_eq!(around("/media/films").as_deref(), Some("/media"));
        assert_eq!(around("/media").as_deref(), Some("/"));
        assert_eq!(around("/"), None, "back to the drives");
        assert_eq!(around(r"D:\Films\New").as_deref(), Some(r"D:\Films"));
        assert_eq!(around(r"D:\Films").as_deref(), Some(r"D:\"));
        assert_eq!(around(r"D:\"), None);
    }

    #[test]
    fn times_are_said_in_words() {
        let t = |kind: &str| Trigger { kind: kind.into(), ..Trigger::default() };
        let daily = Trigger { time_of_day_ticks: Some(210 * MINUTE), ..t("DailyTrigger") };
        assert_eq!(when(&daily), "Every day at 03:30");
        let weekly = Trigger { day_of_week: Some("Sunday".into()), ..t("WeeklyTrigger") };
        assert_eq!(when(&weekly), "Every Sunday at 00:00");
        let every = |minutes| Trigger { interval_ticks: Some(minutes * MINUTE), ..t("IntervalTrigger") };
        assert_eq!(
            [when(&every(720)), when(&every(60)), when(&every(15))],
            ["Every 12 hours", "Every hour", "Every 15 minutes"]
        );
    }
}
