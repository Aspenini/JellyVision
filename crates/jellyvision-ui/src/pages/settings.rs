use super::scroller;
use crate::icons::{CAST, PERSON, TOGETHER};
use crate::lang::{later, tr, trf};
use crate::parts::{self, Room, button, choices, toggles};
use crate::state::{Page, Ui};
use crate::theme::{THEMES, font};
use crate::typing::{Field, opener, ways_out};
use jellyvision_core::{Command, Quality};
use rune::{Align, El, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

const SIZES: [(f32, &str); 5] = [
    (0.85, later("Small")),
    (1.0, later("Normal")),
    (1.25, later("Large")),
    (1.5, later("Larger")),
    (2.0, later("Across the room")),
];
const QUALITIES: [(Quality, &str); 4] = [
    (Quality::Original, later("Original")),
    (Quality::High, later("Up to 20 Mbit/s")),
    (Quality::Medium, later("Up to 8 Mbit/s")),
    (Quality::Low, later("Up to 3 Mbit/s")),
];
/// Code to store, name to show. Files use either form of a code, so both are asked for.
const LANGUAGES: [(&str, &str); 9] = [
    ("", later("The file's choice")),
    ("en,eng", later("English")),
    ("de,deu,ger", later("German")),
    ("fr,fra,fre", later("French")),
    ("es,spa", later("Spanish")),
    ("it,ita", later("Italian")),
    ("ja,jpn", later("Japanese")),
    ("ko,kor", later("Korean")),
    ("sv,swe", later("Swedish")),
];
/// The player's name for a format, and the one on the receiver's box.
const PASSTHROUGH: [(&str, &str); 5] = [
    ("ac3", "Dolby Digital"),
    ("eac3", "Dolby Digital Plus"),
    ("truehd", "Dolby TrueHD"),
    ("dts", "DTS"),
    ("dts-hd", "DTS-HD"),
];
const SPEAKERS: [(u8, &str); 4] = [(0, later("Automatic")), (2, later("Stereo")), (6, "5.1"), (8, "7.1")];
const SUBTITLE_SIZES: [(f64, &str); 5] = [
    (0.7, later("Small")),
    (1.0, later("Normal")),
    (1.3, later("Large")),
    (1.7, later("Larger")),
    (2.2, later("Huge")),
];
const SUBTITLE_PLACES: [(u8, &str); 4] =
    [(100, later("Bottom")), (92, later("Higher")), (84, later("Higher still")), (8, later("Top"))];
/// Found on Windows and macOS; elsewhere the system has something close.
const SUBTITLE_FONTS: [&str; 6] = ["", "Arial", "Verdana", "Trebuchet MS", "Georgia", "Courier New"];
const SUBTITLE_COLORS: [(&str, &str); 4] = [
    ("#FFFFFF", later("White")),
    ("#C8C8C8", later("Grey")),
    ("#FFE44D", later("Yellow")),
    ("#7FE9FF", later("Light blue")),
];
const SLIDES: [(f64, &str); 5] = [
    (3.0, later("3 seconds")),
    (6.0, later("6 seconds")),
    (10.0, later("10 seconds")),
    (20.0, later("20 seconds")),
    (60.0, later("1 minute")),
];
const ON_OFF: [(bool, &str); 2] = [(true, later("On")), (false, later("Off"))];
const CACHES: [(u64, &str); 4] = [(256, "256 MB"), (1024, "1 GB"), (4096, "4 GB"), (16_384, "16 GB")];

pub(super) fn view(s: &Ui, room: Room) -> El {
    let (t, c) = (&s.theme, &s.config);
    let line = |title: &str, detail: &str, control: El| parts::line(s, room, title, detail, control);
    let heading = |title: &str| text(title.to_owned()).font(font::HEADING).color(t.text).mt(26.0).mb(4.0);
    let on_off = |key: &str, name: &str, on: bool, set: fn(&mut jellyvision_core::Config, bool)| {
        choices(s, key, name, &ON_OFF, on, move |s, on, _| s.configure(|c| set(c, on)))
    };

    let mut body =
        col().pl(room.left()).pr(room.gutter).pt(34.0).child(text(tr("Settings")).font(font::PAGE).color(t.text));

    body = body
        .child(heading(tr("Look")))
        .child(line(
            tr("Theme"),
            "",
            choices(s, "theme", tr("Theme"), &THEMES, c.theme, |s, v, _| s.configure(|c| c.theme = v)),
        ))
        .children((!crate::lang::all().is_empty()).then(|| {
            let others = crate::lang::all().iter().map(|l| (&*l.code, &*l.name, &*l.name));
            let known = [("", "system", tr("As the system")), ("en", "English", "English")];
            let all: Vec<_> = known.into_iter().chain(others).collect();
            let choose = |s: &mut Ui, code: &'static str, _: &mut Tx| s.configure(|c| c.language = code.to_owned());
            let now = all.iter().find(|l| l.0 == c.language).map_or("", |l| l.0);
            let pick = parts::choices_as_they_are(s, "language", tr("Language"), &all, now, choose);
            line(tr("Language"), tr("What has no translation yet stays English."), pick)
        }))
        .child(line(
            tr("Size"),
            tr("Makes everything bigger, for a television or a far-away screen."),
            choices(s, "size", tr("Size"), &SIZES, c.scale, |s, v, _| s.configure(|c| c.scale = v)),
        ))
        .child(line(
            tr("Reduce motion"),
            tr("Pages and pictures change without moving. Your system's own setting always counts too."),
            on_off("motion", tr("Reduce motion"), c.reduced_motion, |c, on| c.reduced_motion = on),
        ))
        .child(line(
            tr("Home page"),
            tr("Which rows are on it, and in which order."),
            button(s, "home-open", None, tr("Change the home page"), false).on_press(Ui::arrange_home),
        ))
        .child(heading(tr("Playback")))
        .child(line(
            tr("Quality"),
            tr("Original plays files as they are. A limit has the server convert anything above it."),
            choices(s, "quality", tr("Quality"), &QUALITIES, c.quality, |s, v, _| s.configure(|c| c.quality = v)),
        ))
        .child(line(
            tr("Audio language"),
            "",
            languages(s, "audio", tr("Audio language"), &c.audio_language, |c, v| c.audio_language = v),
        ))
        .child(line(
            tr("Subtitles"),
            tr("Whether they show without being picked."),
            on_off("subtitles", tr("Subtitles"), c.show_subtitles, |c, on| c.show_subtitles = on),
        ))
        .child(line(
            tr("Subtitle language"),
            "",
            languages(s, "subtitle", tr("Subtitle language"), &c.subtitle_language, |c, v| c.subtitle_language = v),
        ))
        .child(line(
            tr("Play the next episode"),
            tr("Goes straight on when an episode ends."),
            on_off("autoplay", tr("Play the next episode"), c.autoplay_next, |c, on| c.autoplay_next = on),
        ))
        .child(line(
            tr("Skip intros"),
            tr("Where the server has marked them. Off shows a button instead."),
            on_off("intros", tr("Skip intros"), c.skip_intros, |c, on| c.skip_intros = on),
        ))
        .children(cfg!(windows).then(|| {
            line(
                tr("Match the screen to the video"),
                tr("In full screen, switches to a refresh rate that shows every frame equally long. \
                 The screen goes dark for a moment."),
                on_off("refresh", tr("Match the screen to the video"), c.match_refresh_rate, |c, on| {
                    c.match_refresh_rate = on;
                }),
            )
        }))
        .child(heading(tr("Subtitles")))
        .child(line(
            tr("Text size"),
            tr("How they look counts for text. Subtitles made of pictures can only be moved and resized."),
            choices(s, "subtitle-size", tr("Text size"), &SUBTITLE_SIZES, c.subtitle_size, |s, v, _| {
                s.configure(|c| c.subtitle_size = v)
            }),
        ))
        .child(line(
            tr("Position"),
            "",
            choices(s, "subtitle-place", tr("Position"), &SUBTITLE_PLACES, c.subtitle_position, |s, v, _| {
                s.configure(|c| c.subtitle_position = v)
            }),
        ))
        .child(line(tr("Font"), "", {
            let names: Vec<_> =
                SUBTITLE_FONTS.iter().map(|f| (*f, if f.is_empty() { tr("Automatic") } else { *f })).collect();
            let now = SUBTITLE_FONTS.iter().find(|f| **f == c.subtitle_font).copied().unwrap_or("?");
            choices(s, "subtitle-font", tr("Font"), &names, now, |s, v, _| s.configure(|c| c.subtitle_font = v.into()))
        }))
        .child(line(tr("Colour"), "", {
            let now = SUBTITLE_COLORS.iter().find(|x| x.0 == c.subtitle_color).map_or("?", |x| x.0);
            choices(s, "subtitle-color", tr("Colour"), &SUBTITLE_COLORS, now, |s, v, _| {
                s.configure(|c| c.subtitle_color = v.into())
            })
        }))
        .child(line(
            tr("On a dark box"),
            tr("Easier to read over busy pictures."),
            on_off("subtitle-box", tr("On a dark box"), c.subtitle_box, |c, on| c.subtitle_box = on),
        ))
        .child(heading(tr("Sound")))
        .child(line(tr("Sound device"), "", devices(s)))
        .child(line(
            tr("Speakers"),
            tr("Automatic goes by what the device says it has."),
            choices(s, "speakers", tr("Speakers"), &SPEAKERS, c.speakers, |s, v, _| s.configure(|c| c.speakers = v)),
        ))
        .child(line(
            tr("Pass through to a receiver"),
            tr("Sends these formats on as they are. Only turn on what your receiver or soundbar can decode: \
             the others would be silent or noise. The volume is then set on the receiver."),
            toggles(s, "passthrough", tr("Pass through to a receiver"), &PASSTHROUGH, &c.passthrough, |s, codec| {
                s.configure(|c| {
                    if !c.passthrough.iter().any(|p| p == codec) {
                        c.passthrough.push(codec.into());
                    } else {
                        c.passthrough.retain(|p| p != codec);
                    }
                })
            }),
        ))
        .child(line(
            tr("Even out loud and quiet"),
            tr("For late evenings. Sound is not passed through while this is on."),
            on_off("even", tr("Even out loud and quiet"), c.even_volume, |c, on| c.even_volume = on),
        ))
        .child(line(
            tr("Take over the sound device"),
            tr("Other programs are silent while something plays."),
            on_off("exclusive", tr("Take over the sound device"), c.exclusive_audio, |c, on| c.exclusive_audio = on),
        ))
        .child(heading(tr("Photos")))
        .child(line(
            tr("Slideshow"),
            tr("How long each photo stays."),
            choices(s, "slides", tr("Slideshow"), &SLIDES, c.slide_seconds, |s, v, _| {
                s.configure(|c| c.slide_seconds = v)
            }),
        ))
        .child(heading(tr("Storage")))
        .child(line(
            tr("Pictures kept on this computer"),
            tr("The oldest go first. A change counts from the next start."),
            choices(s, "cache", tr("Pictures kept"), &CACHES, c.artwork_limit_mb, |s, v, _| {
                s.configure(|c| c.artwork_limit_mb = v)
            }),
        ));
    if s.account.is_some() {
        body = body.child(heading(tr("Other devices"))).child(line(
            tr("Control them from here"),
            tr("Those that have Jellyfin open, signed in to the same server."),
            button(s, "cast-open", Some(&CAST), tr("Other devices"), false)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.cast(None, tx)),
        ));
        body = body.child(line(
            tr("Watch together"),
            tr("Everybody in a group sees the same thing at the same moment, wherever they are."),
            button(s, "together-open", Some(&TOGETHER), tr("Groups"), false)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.meet(tx)),
        ));
    }
    body = body.child(heading(tr("Getting around"))).child(line(
        tr("Keyboard, controller and mouse"),
        tr("Everything can be done with any one of them."),
        button(s, "help-open", None, tr("Keys and buttons"), false).on_press(Ui::toggle_help),
    ));
    if let Some(a) = &s.account {
        body = body.child(heading(tr("Accounts"))).child(line(
            &trf!("{name} on {server}", name = a.user_name, server = a.server_name),
            &a.server,
            button(s, "sign-out", None, tr("Sign out"), false).on_press(|s: &mut Ui| s.engine.send(Command::SignOut)),
        ));
        for (n, other) in c.accounts.iter().filter(|o| !o.is(a)).enumerate() {
            let gone = other.clone();
            body = body.child(line(
                &trf!("{name} on {server}", name = other.user_name, server = other.server_name),
                &other.server,
                button(s, &format!("sign-out-{n}"), None, tr("Sign out"), false)
                    .on_press(move |s: &mut Ui| s.engine.send(Command::Forget(gone.clone()))),
            ));
        }
        body = body.child(line(
            tr("Several people, one computer"),
            tr("Everybody stays signed in. Changing over takes one press, from here or beside the settings."),
            button(s, "accounts-open", Some(&PERSON), tr("Change account"), false).on_press(Ui::choose_account),
        ));
        if c.accounts.len() > 1 {
            body = body.child(line(
                tr("Ask who it is at the start"),
                tr("Otherwise JellyVision goes on with whoever used it last."),
                on_off("ask-who", tr("Ask who it is at the start"), c.ask_who, |c, on| c.ask_who = on),
            ));
        }
    }
    body =
        body.child(row().mt(26.0).child(
            button(s, "quit", None, tr("Quit JellyVision"), false).on_press(|_: &mut Ui, tx: &mut Tx| tx.quit()),
        ));
    let version = concat!("JellyVision ", env!("CARGO_PKG_VERSION"));
    body = body.child(text(version).font(font::META).color(t.faint).mt(30.0));
    scroller(s, room, Page::Settings.key()).child(body).child(el().h(room.foot()))
}

/// The first is the system's choice. A chosen device that isn't there now stays chosen.
fn devices(s: &Ui) -> El {
    let chosen = &s.config.audio_device;
    let mut names = vec![(0, tr("Automatic"))];
    names.extend(s.devices.iter().enumerate().map(|(n, d)| (n + 1, d.name.as_str())));
    let mut now = s.devices.iter().position(|d| d.id == *chosen).map_or(usize::MAX, |n| n + 1);
    if chosen.is_empty() {
        now = 0;
    } else if now == usize::MAX {
        names.push((now, tr("Not connected")));
    }
    choices(s, "device", tr("Sound device"), &names, now, |s, n, _| {
        let id = n.checked_sub(1).map(|n| s.devices.get(n).map(|d| d.id.clone()));
        if let Some(id) = id.unwrap_or(Some(String::new())) {
            s.configure(|c| c.audio_device = id);
        }
    })
}

fn languages(s: &Ui, key: &str, name: &str, chosen: &str, set: fn(&mut jellyvision_core::Config, String)) -> El {
    let names: Vec<(usize, &str)> = LANGUAGES.iter().enumerate().map(|(n, l)| (n, l.1)).collect();
    let chosen = LANGUAGES.iter().position(|l| l.0 == chosen).unwrap_or(usize::MAX);
    choices(s, key, name, &names, chosen, move |s, n, _| s.configure(|c| set(c, LANGUAGES[n].0.to_owned())))
}

/// A labelled text field.
pub(super) fn field(
    s: &Ui,
    key: &str,
    label: &str,
    hint: &str,
    value: &TextEdit,
    edit: fn(&mut Ui) -> &mut TextEdit,
    submit: fn(&mut Ui, &mut Tx),
) -> El {
    let t = &s.theme;
    let input = text_input(value, TextStyle::new(16.0, 460.0));
    let known = Field::of(key);
    let input = match known {
        Some(field) => ways_out(input, field),
        None => input,
    };
    let input = input
        .key(key.to_owned())
        .label(label.to_owned())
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
        .placeholder(hint.to_owned(), t.faint)
        .on_edit(edit)
        .on_submit(submit);
    col()
        .gap(7.0)
        .child(text(label.to_owned()).font(font::META).color(t.soft))
        .child(row().w_full().gap(8.0).items_center().child(input).children(known.map(|field| opener(s, key, field))))
}
