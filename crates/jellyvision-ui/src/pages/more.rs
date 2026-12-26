//! What else there is to a playing video: its versions, how it fits the screen, and how it plays.

use super::player::{line, white};
use crate::format;
use crate::lang::{later, tr, trf};
use crate::parts::Room;
use crate::state::Ui;
use crate::theme::font;
use crate::watch::Watching;
use jellyvision_core::api::{MediaSource, MediaStream};
use jellyvision_core::{Conversion, Picture, Playback};
use jellyvision_player::{Facts, Status};
use rune::{Color, El, Tx, col, row, text};

pub(crate) const PICTURES: [(Picture, &str); 5] = [
    (Picture::Whole, later("Whole picture")),
    (Picture::Fill, later("Fill the screen")),
    (Picture::Stretch, later("Stretch")),
    (Picture::Wide, "16:9"),
    (Picture::Old, "4:3"),
];

fn heading(name: &str) -> El {
    text(name.to_owned()).font(font::META).color(white(0.6)).px(14.0).pt(12.0).pb(4.0)
}

pub(super) fn lines(s: &Ui, w: &Watching) -> Vec<El> {
    let mut out = Vec::new();
    let playing = w.playback.as_deref();
    let versions = playing.map_or(&[][..], |p| &p.item.media_sources);
    if versions.len() > 1 {
        out.push(heading(tr("Version")));
        for (n, source) in versions.iter().enumerate() {
            let (id, on) = (source.id.clone(), playing.is_some_and(|p| p.source == source.id));
            // Only one line of a menu can be where the focus starts, and that is the picture's.
            out.push(
                line(format!("version-{n}"), format::version(source), on)
                    .key(format!("version-{n}"))
                    .on_press(move |s: &mut Ui| s.pick_version(id.clone())),
            );
        }
    }
    out.push(heading(tr("Picture")));
    for (picture, name) in PICTURES {
        out.push(
            line(format!("picture-{picture:?}"), tr(name).to_owned(), s.config.picture == picture)
                .on_press(move |s: &mut Ui| s.configure(|c| c.picture = picture)),
        );
    }
    out.push(heading(tr("Playback")));
    out.push(
        line("player-details".into(), tr("Show playback details").to_owned(), s.inspecting)
            .key("player-details")
            .role("menuitemcheckbox")
            .on_press(|s: &mut Ui, tx: &mut Tx| {
                s.inspecting = !s.inspecting;
                s.close_menu();
                s.show_controls(tx);
                tx.animated();
            }),
    );
    out
}

/// Why the server converts, for people.
fn reasons(w: &Watching, c: &Conversion) -> String {
    if c.reasons.is_empty() {
        let why = if w.converting {
            tr("The original didn't play on this computer")
        } else {
            tr("The quality chosen in Settings, or something only the server can add")
        };
        return why.to_owned();
    }
    let mut out: Vec<&str> = Vec::new();
    for reason in &c.reasons {
        let said = match reason.as_str() {
            "ContainerBitrateExceedsLimit" | "VideoBitrateNotSupported" | "AudioBitrateNotSupported" => {
                tr("Its bitrate is above the quality chosen in Settings")
            }
            "DirectPlayError" => tr("The original didn't play on this computer"),
            r if r.starts_with("Subtitle") => tr("Its subtitles have to be drawn into the picture"),
            r if r.starts_with("Container") => tr("The kind of file"),
            r if r.contains("Audio") => tr("The kind of sound"),
            r if r.starts_with("Video") => tr("The kind of video"),
            other => other,
        };
        if !out.contains(&said) {
            out.push(said);
        }
    }
    out.join(", ")
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("  ·  ")
}

fn stream(s: &MediaStream) -> String {
    let codec = joined([s.codec.as_ref().map(|c| c.to_uppercase()), s.profile.clone()]);
    joined([
        Some(codec),
        s.width.zip(s.height).map(|(w, h)| format!("{w} × {h}")),
        s.video_range_type.clone(),
        s.bit_depth.filter(|_| s.width.is_some()).map(|b| trf!("{n} bit", n = b)),
        s.real_frame_rate.map(|f| trf!("{n} frames a second", n = (f64::from(f) * 1000.0).round() / 1000.0)),
        s.channels.map(channels),
        s.sample_rate.map(|r| format!("{} kHz", f64::from(r) / 1000.0)),
        s.bit_rate.map(|b| format::bitrate(b as f64)),
        s.language.as_ref().map(|l| l.to_uppercase()),
    ])
}

fn channels(n: i32) -> String {
    match n {
        1 => tr("Mono").into(),
        2 => tr("Stereo").into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => trf!("{n} channels", n = n),
    }
}

fn arriving(f: &Facts) -> (String, String) {
    let range = match f.gamma.as_str() {
        "pq" => "HDR",
        "hlg" => "HLG",
        "" => "",
        _ => "SDR",
    };
    let rate = |bits: f64| (bits > 0.0).then(|| format::bitrate(bits));
    let picture = joined([
        Some(f.video_codec.to_uppercase()),
        (f.width > 0).then(|| format!("{} × {}", f.width, f.height)),
        Some(range.into()),
        rate(f.video_bitrate),
    ]);
    let sound = joined([
        Some(f.audio_codec.to_uppercase()),
        (f.channels > 0).then(|| channels(f.channels as i32)),
        (f.sample_rate > 0).then(|| format!("{} kHz", f.sample_rate as f64 / 1000.0)),
        rate(f.audio_bitrate),
    ]);
    (picture, sound)
}

/// Everything known about how the video plays, in groups of a name and a value.
fn known(w: &Watching, p: &Playback, st: &Status) -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let mut server = vec![(
        later("Sent as"),
        match &p.conversion {
            None => tr("The original, as it is").to_owned(),
            Some(_) => tr("Converted by the server").to_owned(),
        },
    )];
    if let Some(c) = &p.conversion {
        server.push((later("Because of"), reasons(w, c)));
        let upper = |x: &Option<String>| x.as_ref().map(|x| x.to_uppercase());
        server.push((
            later("Into"),
            joined([upper(&c.video), upper(&c.audio), c.bitrate.map(|b| format::bitrate(b as f64))]),
        ));
    }
    let mut out = vec![(later("From the server"), server)];
    if let Some(source) = p.item.media_sources.iter().find(|x| x.id == p.source) {
        let first = |kind: &str| source.media_streams.iter().find(|x| x.kind == kind).map(stream).unwrap_or_default();
        out.push((
            later("The original"),
            vec![(later("File"), file(source)), (later("Video"), first("Video")), (later("Sound"), first("Audio"))],
        ));
    }
    let (picture, sound) = arriving(&st.facts);
    let decoder = if st.decoder.is_empty() {
        tr("The processor").to_owned()
    } else {
        trf!("The graphics card ({name})", name = st.decoder)
    };
    let ahead = (st.buffered - st.time).max(0.0);
    out.push((
        later("On this computer"),
        vec![
            (later("Video"), picture),
            (later("Sound"), sound),
            (later("Decoded by"), decoder),
            (later("Frames left out"), st.dropped_frames.to_string()),
            (later("Loaded ahead"), format!("{ahead:.0} s")),
            (later("From the network"), format::bitrate(st.facts.network * 8.0)),
        ],
    ));
    for (_, lines) in &mut out {
        lines.retain(|l| !l.1.is_empty());
    }
    out
}

fn file(source: &MediaSource) -> String {
    joined([
        source.name.clone(),
        source.container.as_ref().map(|c| c.to_uppercase()),
        source.size.filter(|b| *b > 0).map(format::size),
        source.bitrate.map(|b| format::bitrate(b as f64)),
    ])
}

/// Over the picture, without taking anything away from what is under it.
pub(super) fn details(s: &Ui, w: &Watching, room: Room) -> El {
    let wide = (room.w - room.gutter * 2.0).min(560.0);
    let name = if wide < 420.0 { 96.0 } else { 130.0 };
    let groups = w.playback.as_deref().map(|p| known(w, p, &w.status)).unwrap_or_default();
    let title = |t: &str| text(tr(t).to_owned()).font(font::CARD).color(white(1.0)).pt(8.0);
    let picture = PICTURES.iter().find(|p| p.0 == s.config.picture).map_or("", |p| tr(p.1));
    let line = |what: &str, value: String| {
        row()
            .w_full()
            .gap(12.0)
            .child(text(tr(what).to_owned()).font(font::META).color(white(0.6)).w(name).wrap())
            .child(text(value).font(font::META).color(white(0.92)).max_w(wide - name - 44.0).wrap())
    };
    col()
        .key("details")
        .role("group")
        .label(tr("Playback details").to_owned())
        .pin(Some(room.gutter), Some(88.0), None, None)
        .w(wide)
        .max_h((room.h - 270.0).max(120.0))
        .clip_rounded(14.0)
        .fill(Color::srgb(0x101214).alpha(0.86))
        .inert()
        .px(16.0)
        .pt(6.0)
        .pb(14.0)
        .gap(4.0)
        .children(groups.into_iter().flat_map(|(group, lines)| {
            std::iter::once(title(group)).chain(lines.into_iter().map(|(what, value)| line(what, value)))
        }))
        .child(line(later("Picture"), picture.to_owned()))
}
