use jellyvision_core::{Item, ItemKind};

/// `1 h 52 min`, or `42 min` under an hour.
pub fn runtime(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round().max(1.0) as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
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

/// `Friday`
pub fn weekday(seconds: i64) -> String {
    local(seconds, "%A")
}

/// `Friday, 2 January`
pub fn date(seconds: i64) -> String {
    local(seconds, "%A, %-d %B")
}

/// `+0.25 s`, `−1.50 s`, or `0 s`.
pub fn offset(seconds: f64) -> String {
    // Rounded first, so that what adding up steps leaves over doesn't show as "−0.00 s".
    let shown = (seconds * 100.0).round() / 100.0;
    if shown == 0.0 { "0 s".into() } else { format!("{shown:+.2} s").replace('-', "−") }
}

/// `S2 E5`, for episodes that know where they belong.
pub fn episode_number(item: &Item) -> Option<String> {
    Some(match (item.parent_index_number, item.index_number?) {
        (Some(0), e) => format!("Special {e}"),
        (Some(s), e) => format!("S{s} E{e}"),
        (None, e) => format!("Episode {e}"),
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
    let own = item.album_artist.clone().filter(|_| item.kind == ItemKind::MusicAlbum || item.artists.is_empty());
    own.unwrap_or_else(|| item.artists.join(", "))
}

/// What kind of extra something is, in words.
pub fn extra(item: &Item) -> &'static str {
    match item.extra_type.as_deref() {
        Some("Trailer") => "Trailer",
        Some("BehindTheScenes") => "Behind the scenes",
        Some("DeletedScene") => "Deleted scene",
        Some("Interview") => "Interview",
        Some("Scene") => "Scene",
        Some("Sample") => "Sample",
        Some("Featurette") => "Featurette",
        Some("Short") => "Short film",
        Some("ThemeVideo") => "Theme video",
        _ if item.kind == ItemKind::Trailer => "Trailer",
        _ => "Extra",
    }
}

pub fn left(item: &Item) -> Option<String> {
    let progress = f64::from(item.progress());
    let total = item.runtime_seconds()?;
    (progress > 0.0).then(|| format!("{} left", runtime(total * (1.0 - progress))))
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

/// `4K HDR10 · HEVC · 5.1` from the first source's streams.
pub fn technical(item: &Item) -> Vec<String> {
    let Some(source) = item.media_sources.first() else { return Vec::new() };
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
            1 => "Mono".into(),
            2 => "Stereo".into(),
            6 => "5.1".into(),
            8 => "7.1".into(),
            c => format!("{c} channels"),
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
}
