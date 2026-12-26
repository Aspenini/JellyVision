use crate::lang::{later, tr, trf};
use jellyvision_core::api::MediaSource;
use jellyvision_core::{Item, ItemKind};

/// `1 h 52 min`, or `42 min` under an hour.
pub fn runtime(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(1.0) as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => trf!("{m} min", m = m),
        (h, 0) => trf!("{h} h", h = h),
        (h, m) => trf!("{h} h {m} min", h = h, m = m),
    }
}

/// `1:02:33`, or `2:33` under an hour.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// As clocks here show it.
fn local(seconds: i64, how: &str) -> String {
    let time = jiff::Timestamp::from_second(seconds).unwrap_or_default();
    time.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime(how).to_string()
}

/// `18:30`
pub fn time(seconds: i64) -> String {
    local(seconds, "%H:%M")
}

const MONTHS: [&str; 12] = [
    later("January"),
    later("February"),
    later("March"),
    later("April"),
    later("May"),
    later("June"),
    later("July"),
    later("August"),
    later("September"),
    later("October"),
    later("November"),
    later("December"),
];

/// `Friday`
pub fn weekday(seconds: i64) -> String {
    tr(&local(seconds, "%A")).to_owned()
}

/// `Friday, 2 January`
pub fn date(seconds: i64) -> String {
    let (day, month) = (local(seconds, "%-d"), local(seconds, "%B"));
    trf!("{weekday}, {day} {month}", weekday = weekday(seconds), day = day, month = tr(&month))
}

/// Seconds since 1970, from what the server writes.
pub fn moment(date: &str) -> Option<i64> {
    date.parse::<jiff::Timestamp>().ok().map(|t| t.as_second())
}

/// `2 January 2026, 18:30`. A camera's clock is taken as it is: the server knows no zone for it.
pub fn day_and_time(seconds: i64) -> String {
    said(seconds, jiff::tz::TimeZone::UTC)
}

fn said(seconds: i64, zone: jiff::tz::TimeZone) -> String {
    let time = jiff::Timestamp::from_second(seconds).unwrap_or_default().to_zoned_datetime(zone);
    let month = tr(MONTHS[time.month().clamp(1, 12) as usize - 1]);
    let clock = time.strftime("%H:%M");
    trf!("{day} {month} {year}, {time}", day = time.day(), month = month, year = time.year(), time = clock)
}

/// `2 January 2026, 18:30`, here, from what the server writes. Empty for never.
pub fn when(date: &str) -> String {
    // The server's never is the year 1.
    moment(date).filter(|t| *t > 0).map(|t| said(t, jiff::tz::TimeZone::system())).unwrap_or_default()
}

/// `+0.25 s`, `−1.50 s`, or `0 s`.
pub fn offset(seconds: f64) -> String {
    // Rounded first, so that what adding up steps leaves over doesn't show as "−0.00 s".
    let shown = (seconds * 100.0).round() / 100.0;
    if shown == 0.0 { "0 s".into() } else { format!("{shown:+.2} s").replace('-', "−") }
}

/// What somebody did for a title, from the server's word for it.
pub fn part_of(kind: &str) -> &str {
    match kind {
        "Actor" => tr("Actor"),
        "GuestStar" => tr("Guest star"),
        "Director" => tr("Director"),
        "Writer" => tr("Writer"),
        "Producer" => tr("Producer"),
        "Creator" => tr("Creator"),
        "Composer" => tr("Composer"),
        "Conductor" => tr("Conductor"),
        "Lyricist" => tr("Lyricist"),
        "Arranger" => tr("Arranger"),
        "Author" => tr("Author"),
        "Narrator" => tr("Narrator"),
        "Illustrator" => tr("Illustrator"),
        "Translator" => tr("Translator"),
        "Editor" => tr("Editor"),
        "Penciller" => tr("Pencils"),
        "Inker" => tr("Inks"),
        "Letterer" => tr("Lettering"),
        "Colorist" => tr("Colours"),
        "CoverArtist" => tr("Cover"),
        other => other,
    }
}

/// `S2 E5`, for episodes that know where they belong.
pub fn episode_number(item: &Item) -> Option<String> {
    Some(match (item.parent_index_number, item.index_number?) {
        (Some(0), e) => trf!("Special {e}", e = e),
        (Some(s), e) => format!("S{s} E{e}"),
        (None, e) => trf!("Episode {e}", e = e),
    })
}

/// The big title: a series for its episodes, the name for everything else.
pub fn title(item: &Item) -> &str {
    match (item.kind, &item.series_name) {
        (ItemKind::Episode, Some(series)) => series,
        _ => &item.name,
    }
}

/// Everybody on a song, or whose album it is.
pub fn artists(item: &Item) -> String {
    // Of a recorded book it is who wrote it, and maybe who reads.
    let own = item.album_artist.clone().filter(|_| item.kind == ItemKind::MusicAlbum || item.artists.is_empty());
    own.unwrap_or_else(|| item.artists.join(", "))
}

/// What kind of extra something is, in words.
pub fn extra(item: &Item) -> &'static str {
    match item.extra_type.as_deref() {
        Some("Trailer") => tr("Trailer"),
        Some("BehindTheScenes") => tr("Behind the scenes"),
        Some("DeletedScene") => tr("Deleted scene"),
        Some("Interview") => tr("Interview"),
        Some("Scene") => tr("Scene"),
        Some("Sample") => tr("Sample"),
        Some("Featurette") => tr("Featurette"),
        Some("Short") => tr("Short film"),
        Some("ThemeVideo") => tr("Theme video"),
        _ if item.kind == ItemKind::Trailer => tr("Trailer"),
        _ => tr("Extra"),
    }
}

/// What pressing the tick does.
pub fn mark(item: &Item) -> &'static str {
    match (item.kind, item.user_data.played) {
        (ItemKind::Book, true) => tr("Mark as unread"),
        (ItemKind::Book, false) => tr("Mark as read"),
        (ItemKind::AudioBook, true) => tr("Mark as not heard"),
        (ItemKind::AudioBook, false) => tr("Mark as heard"),
        (_, true) => tr("Mark as unwatched"),
        (_, false) => tr("Mark as watched"),
    }
}

pub fn left(item: &Item) -> Option<String> {
    let progress = f64::from(item.progress());
    let total = item.runtime_seconds()?;
    (progress > 0.0).then(|| trf!("{time} left", time = runtime(total * (1.0 - progress))))
}

/// Year, length, age rating and score, as far as they are known.
pub fn facts(item: &Item) -> Vec<String> {
    let mut out = Vec::new();
    if item.kind == ItemKind::Episode {
        out.extend(episode_number(item).map(|n| format!("{n}  {}", item.name)));
    } else {
        out.extend(item.production_year.map(|y| y.to_string()));
    }
    out.extend(item.runtime_seconds().map(runtime));
    out.extend(item.official_rating.clone());
    out.extend(item.community_rating.map(|r| format!("★ {r:.1}")));
    out
}

/// `24.5 GB`
pub fn size(bytes: i64) -> String {
    match bytes as f64 {
        b if b >= 1e12 => trf!("{n} TB", n = format!("{:.2}", b / 1e12)),
        b if b >= 1e9 => trf!("{n} GB", n = format!("{:.1}", b / 1e9)),
        b if b >= 1e6 => trf!("{n} MB", n = format!("{:.0}", b / 1e6)),
        b => trf!("{n} kB", n = (b / 1e3).ceil()),
    }
}

/// `32.0 Mbit/s`
pub fn bitrate(bits: f64) -> String {
    if bits >= 1e6 { format!("{:.1} Mbit/s", bits / 1e6) } else { format!("{:.0} kbit/s", bits / 1e3) }
}

/// What tells one version of a title from the others.
pub fn version(source: &MediaSource) -> String {
    let facts = technical(source);
    let known = facts.iter().take(3).cloned().collect::<Vec<_>>().join(" ");
    match source.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) if known.is_empty() || facts.iter().any(|f| f.eq_ignore_ascii_case(name)) => name.to_owned(),
        Some(name) => format!("{name}  ·  {known}"),
        None => known,
    }
}

/// `4K HDR10 · HEVC · 5.1` from a source's streams.
pub fn technical(source: &MediaSource) -> Vec<String> {
    let first = |kind: &str| source.media_streams.iter().find(|s| s.kind == kind);
    let mut out = Vec::new();
    if let Some(v) = first("Video") {
        out.extend(v.width.map(|w| match w {
            3000.. => "4K".into(),
            1800.. => "1080p".into(),
            1200.. => "720p".into(),
            _ => "SD".to_owned(),
        }));
        out.extend(v.video_range_type.as_deref().filter(|r| *r != "SDR" && *r != "Unknown").map(|r| match r {
            r if r.starts_with("DOVI") => "Dolby Vision".into(),
            r => r.to_owned(),
        }));
        out.extend(v.codec.as_deref().map(str::to_uppercase));
    }
    if let Some(a) = first("Audio") {
        out.extend(a.channels.map(|c| match c {
            1 => tr("Mono").into(),
            2 => tr("Stereo").into(),
            6 => "5.1".into(),
            8 => "7.1".into(),
            c => trf!("{c} channels", c = c),
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_naturally() {
        assert_eq!([runtime(6720.0), runtime(3600.0), runtime(20.0)], ["1 h 52 min", "1 h", "1 min"]);
        assert_eq!([clock(3753.0), clock(153.9), clock(-1.0)], ["1:02:33", "2:33", "0:00"]);
    }

    #[test]
    fn offsets_say_which_way() {
        assert_eq!(
            [offset(0.25), offset(-1.5), offset(0.1 + 0.2 - 0.3), offset(-0.0)],
            ["+0.25 s", "−1.50 s", "0 s", "0 s"]
        );
    }

    #[test]
    fn episodes_go_under_their_series_name() {
        let e = Item {
            name: "Pilot".into(),
            kind: ItemKind::Episode,
            series_name: Some("Harbour".into()),
            index_number: Some(1),
            parent_index_number: Some(2),
            ..Default::default()
        };
        assert_eq!((title(&e), &*facts(&e)[0]), ("Harbour", "S2 E1  Pilot"));
    }

    #[test]
    fn versions_are_told_apart() {
        let source = |name: &str, width| {
            let stream = jellyvision_core::api::MediaStream {
                kind: "Video".into(),
                width: Some(width),
                codec: Some("hevc".into()),
                ..Default::default()
            };
            MediaSource { name: Some(name.into()), media_streams: vec![stream], ..Default::default() }
        };
        assert_eq!(version(&source("4K", 3840)), "4K");
        assert_eq!(version(&source("Director's cut", 1920)), "Director's cut  ·  1080p HEVC");
        assert_eq!([size(24_500_000_000), size(700_000)], ["24.5 GB", "700 kB"]);
        assert_eq!([bitrate(32e6), bitrate(192e3)], ["32.0 Mbit/s", "192 kbit/s"]);
    }
}
