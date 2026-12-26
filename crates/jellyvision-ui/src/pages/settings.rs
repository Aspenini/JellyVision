use super::scroller;
use crate::icons::{CAST, TOGETHER};
use crate::parts::{Room, button, choices, toggles};
use crate::state::{Page, Ui};
use crate::theme::{THEMES, font};
use crate::typing::{Field, opener, ways_out};
use jellyvision_core::{Command, Quality};
use rune::{Align, El, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

const SIZES: [(f32, &str); 5] =
    [(0.85, "Small"), (1.0, "Normal"), (1.25, "Large"), (1.5, "Larger"), (2.0, "Across the room")];
const QUALITIES: [(Quality, &str); 4] = [
    (Quality::Original, "Original"),
    (Quality::High, "Up to 20 Mbit/s"),
    (Quality::Medium, "Up to 8 Mbit/s"),
    (Quality::Low, "Up to 3 Mbit/s"),
];
/// Code to store, name to show. Files use either form of a code, so both are asked for.
const LANGUAGES: [(&str, &str); 9] = [
    ("", "The file's choice"),
    ("en,eng", "English"),
    ("de,deu,ger", "German"),
    ("fr,fra,fre", "French"),
    ("es,spa", "Spanish"),
    ("it,ita", "Italian"),
    ("ja,jpn", "Japanese"),
    ("ko,kor", "Korean"),
    ("sv,swe", "Swedish"),
];
/// The player's name for a format, and the one on the receiver's box.
const PASSTHROUGH: [(&str, &str); 5] = [
    ("ac3", "Dolby Digital"),
    ("eac3", "Dolby Digital Plus"),
    ("truehd", "Dolby TrueHD"),
    ("dts", "DTS"),
    ("dts-hd", "DTS-HD"),
];
const SPEAKERS: [(u8, &str); 4] = [(0, "Automatic"), (2, "Stereo"), (6, "5.1"), (8, "7.1")];
const SUBTITLE_SIZES: [(f64, &str); 5] =
    [(0.7, "Small"), (1.0, "Normal"), (1.3, "Large"), (1.7, "Larger"), (2.2, "Huge")];
const SUBTITLE_PLACES: [(u8, &str); 4] = [(100, "Bottom"), (92, "Higher"), (84, "Higher still"), (8, "Top")];
/// Found on Windows and macOS; elsewhere the system has something close.
const SUBTITLE_FONTS: [&str; 6] = ["", "Arial", "Verdana", "Trebuchet MS", "Georgia", "Courier New"];
const SUBTITLE_COLORS: [(&str, &str); 4] =
    [("#FFFFFF", "White"), ("#C8C8C8", "Grey"), ("#FFE44D", "Yellow"), ("#7FE9FF", "Light blue")];
const ON_OFF: [(bool, &str); 2] = [(true, "On"), (false, "Off")];
const CACHES: [(u64, &str); 4] = [(256, "256 MB"), (1024, "1 GB"), (4096, "4 GB"), (16_384, "16 GB")];

pub(super) fn view(s: &Ui, room: Room) -> El {
    let (t, c) = (&s.theme, &s.config);
    let line = |title: &str, detail: &str, control: El| {
        let below = room.w < 980.0;
        let words = col()
            .gap(3.0)
            .w(if below { room.content() } else { 330.0 })
            .child(text(title.to_owned()).font(font::CARD).color(t.text).wrap())
            .children((!detail.is_empty()).then(|| text(detail.to_owned()).font(font::META).color(t.faint).wrap()));
        let line = if below { col().gap(12.0) } else { row().gap(32.0).items_center() };
        // Chips only wrap once they know where to stop.
        let rest = if below { room.content() } else { room.content() - 362.0 };
        line.py(15.0).child(words).child(control.max_w(rest))
    };
    let heading = |title: &str| text(title.to_owned()).font(font::HEADING).color(t.text).mt(26.0).mb(4.0);
    let on_off = |key: &str, name: &str, on: bool, set: fn(&mut jellyvision_core::Config, bool)| {
        choices(s, key, name, &ON_OFF, on, move |s, on, _| s.configure(|c| set(c, on)))
    };

    let mut body =
        col().pl(room.left()).pr(room.gutter).pt(34.0).child(text("Settings").font(font::PAGE).color(t.text));

    body = body
        .child(heading("Look"))
        .child(line(
            "Theme",
            "",
            choices(s, "theme", "Theme", &THEMES, c.theme, |s, v, _| s.configure(|c| c.theme = v)),
        ))
        .child(line(
            "Size",
            "Makes everything bigger, for a television or a far-away screen.",
            choices(s, "size", "Size", &SIZES, c.scale, |s, v, _| s.configure(|c| c.scale = v)),
        ))
        .child(line(
            "Reduce motion",
            "Pages and pictures change without moving. Your system's own setting always counts too.",
            on_off("motion", "Reduce motion", c.reduced_motion, |c, on| c.reduced_motion = on),
        ))
        .child(heading("Playback"))
        .child(line(
            "Quality",
            "Original plays files as they are. A limit has the server convert anything above it.",
            choices(s, "quality", "Quality", &QUALITIES, c.quality, |s, v, _| s.configure(|c| c.quality = v)),
        ))
        .child(line(
            "Audio language",
            "",
            languages(s, "audio", "Audio language", &c.audio_language, |c, v| c.audio_language = v),
        ))
        .child(line(
            "Subtitles",
            "Whether they show without being picked.",
            on_off("subtitles", "Subtitles", c.show_subtitles, |c, on| c.show_subtitles = on),
        ))
        .child(line(
            "Subtitle language",
            "",
            languages(s, "subtitle", "Subtitle language", &c.subtitle_language, |c, v| c.subtitle_language = v),
        ))
        .child(line(
            "Play the next episode",
            "Goes straight on when an episode ends.",
            on_off("autoplay", "Play the next episode", c.autoplay_next, |c, on| c.autoplay_next = on),
        ))
        .child(line(
            "Skip intros",
            "Where the server has marked them. Off shows a button instead.",
            on_off("intros", "Skip intros", c.skip_intros, |c, on| c.skip_intros = on),
        ))
        .children(cfg!(windows).then(|| {
            line(
                "Match the screen to the video",
                "In full screen, switches to a refresh rate that shows every frame equally long. \
                 The screen goes dark for a moment.",
                on_off("refresh", "Match the screen to the video", c.match_refresh_rate, |c, on| {
                    c.match_refresh_rate = on;
                }),
            )
        }))
        .child(heading("Subtitles"))
        .child(line(
            "Text size",
            "How they look counts for text. Subtitles made of pictures can only be moved and resized.",
            choices(s, "subtitle-size", "Text size", &SUBTITLE_SIZES, c.subtitle_size, |s, v, _| {
                s.configure(|c| c.subtitle_size = v)
            }),
        ))
        .child(line(
            "Position",
            "",
            choices(s, "subtitle-place", "Position", &SUBTITLE_PLACES, c.subtitle_position, |s, v, _| {
                s.configure(|c| c.subtitle_position = v)
            }),
        ))
        .child(line("Font", "", {
            let names: Vec<_> =
                SUBTITLE_FONTS.iter().map(|f| (*f, if f.is_empty() { "Automatic" } else { *f })).collect();
            let now = SUBTITLE_FONTS.iter().find(|f| **f == c.subtitle_font).copied().unwrap_or("?");
            choices(s, "subtitle-font", "Font", &names, now, |s, v, _| s.configure(|c| c.subtitle_font = v.into()))
        }))
        .child(line("Colour", "", {
            let now = SUBTITLE_COLORS.iter().find(|x| x.0 == c.subtitle_color).map_or("?", |x| x.0);
            choices(s, "subtitle-color", "Colour", &SUBTITLE_COLORS, now, |s, v, _| {
                s.configure(|c| c.subtitle_color = v.into())
            })
        }))
        .child(line(
            "On a dark box",
            "Easier to read over busy pictures.",
            on_off("subtitle-box", "On a dark box", c.subtitle_box, |c, on| c.subtitle_box = on),
        ))
        .child(heading("Sound"))
        .child(line("Sound device", "", devices(s)))
        .child(line(
            "Speakers",
            "Automatic goes by what the device says it has.",
            choices(s, "speakers", "Speakers", &SPEAKERS, c.speakers, |s, v, _| s.configure(|c| c.speakers = v)),
        ))
        .child(line(
            "Pass through to a receiver",
            "Sends these formats on as they are. Only turn on what your receiver or soundbar can decode: \
             the others would be silent or noise. The volume is then set on the receiver.",
            toggles(s, "passthrough", "Pass through to a receiver", &PASSTHROUGH, &c.passthrough, |s, codec| {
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
            "Even out loud and quiet",
            "For late evenings. Sound is not passed through while this is on.",
            on_off("even", "Even out loud and quiet", c.even_volume, |c, on| c.even_volume = on),
        ))
        .child(line(
            "Take over the sound device",
            "Other programs are silent while something plays.",
            on_off("exclusive", "Take over the sound device", c.exclusive_audio, |c, on| c.exclusive_audio = on),
        ))
        .child(heading("Storage"))
        .child(line(
            "Pictures kept on this computer",
            "The oldest go first. A change counts from the next start.",
            choices(s, "cache", "Pictures kept", &CACHES, c.artwork_limit_mb, |s, v, _| {
                s.configure(|c| c.artwork_limit_mb = v)
            }),
        ));
    if s.account.is_some() {
        body = body.child(heading("Other devices")).child(line(
            "Control them from here",
            "Those that have Jellyfin open, signed in to the same server.",
            button(s, "cast-open", Some(&CAST), "Other devices", false)
                .on_press(|s: &mut Ui, tx: &mut Tx| s.cast(None, tx)),
        ));
        body = body.child(line(
            "Watch together",
            "Everybody in a group sees the same thing at the same moment, wherever they are.",
            button(s, "together-open", Some(&TOGETHER), "Groups", false).on_press(|s: &mut Ui, tx: &mut Tx| s.meet(tx)),
        ));
    }
    body = body.child(heading("Getting around")).child(line(
        "Keyboard, controller and mouse",
        "Everything can be done with any one of them.",
        button(s, "help-open", None, "Keys and buttons", false).on_press(Ui::toggle_help),
    ));
    if let Some(a) = &s.account {
        body = body.child(heading("Account")).child(line(
            &format!("{} on {}", a.user_name, a.server_name),
            &a.server,
            button(s, "sign-out", None, "Sign out", false).on_press(|s: &mut Ui| s.engine.send(Command::SignOut)),
        ));
    }
    body = body.child(
        row()
            .mt(26.0)
            .child(button(s, "quit", None, "Quit JellyVision", false).on_press(|_: &mut Ui, tx: &mut Tx| tx.quit())),
    );
    let version = concat!("JellyVision ", env!("CARGO_PKG_VERSION"));
    body = body.child(text(version).font(font::META).color(t.faint).mt(30.0));
    scroller(s, room, Page::Settings.key()).child(body).child(el().h(room.foot()))
}

/// The first is the system's choice. A chosen device that isn't there now stays chosen.
fn devices(s: &Ui) -> El {
    let chosen = &s.config.audio_device;
    let mut names = vec![(0, "Automatic")];
    names.extend(s.devices.iter().enumerate().map(|(n, d)| (n + 1, d.name.as_str())));
    let mut now = s.devices.iter().position(|d| d.id == *chosen).map_or(usize::MAX, |n| n + 1);
    if chosen.is_empty() {
        now = 0;
    } else if now == usize::MAX {
        names.push((now, "Not connected"));
    }
    choices(s, "device", "Sound device", &names, now, |s, n, _| {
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
