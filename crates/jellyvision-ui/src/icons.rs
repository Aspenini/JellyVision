//! One set, drawn on a 24-unit grid with a 1.8-unit line.

use rune::Icon;

macro_rules! icons {
    ($($name:ident = $body:literal;)*) => {
        $(pub static $name: Icon = Icon { name: stringify!($name), view: 24.0, body: $body };)*
    };
}

macro_rules! line_icons {
    ($($name:ident = $body:literal;)*) => {
        $(pub static $name: Icon = Icon { name: stringify!($name), view: 24.0, body: concat!(
            r#"<g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
            $body, "</g>") };)*
    };
}

line_icons! {
    HOME = r#"<path d="M4 11.2 12 4.5l8 6.7V19a1 1 0 0 1-1 1h-4.5v-5.5h-5V20H5a1 1 0 0 1-1-1z"/>"#;
    FILM = r#"<rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M8 5v14M16 5v14M3.5 12H8M16 12h4.5"/>"#;
    SERIES = r#"<rect x="3.5" y="7.5" width="17" height="11.5" rx="2"/><path d="m8.5 3.8 3.5 3.7 3.5-3.7"/>"#;
    FOLDER = r#"<path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"#;
    SEARCH = r#"<circle cx="11" cy="11" r="6.2"/><path d="m15.8 15.8 4.4 4.4"/>"#;
    SETTINGS = r#"<path d="M4 8h9M18 8h2M4 16h2M11 16h9"/><circle cx="15.5" cy="8" r="2.5"/><circle cx="8.5" cy="16" r="2.5"/>"#;
    BACK = r#"<path d="M19.5 12h-15M10.5 5.8 4.3 12l6.2 6.2"/>"#;
    HEART = r#"<path d="M12 19.7S4 15 4 9.4A4.3 4.3 0 0 1 12 7.2a4.3 4.3 0 0 1 8 2.2c0 5.6-8 10.3-8 10.3z"/>"#;
    CHECK = r#"<path d="m5 12.6 4.6 4.6L19.2 7.4"/>"#;
    RESTART = r#"<path d="M5 12a7 7 0 1 0 2.2-5.1L4.5 9.5M4.5 4.8v4.7h4.7"/>"#;
    VOLUME = r#"<path d="M4 9.7v4.6h3.4L12 18.2V5.8L7.4 9.7zM15.5 9.2a4 4 0 0 1 0 5.6M18.2 6.6a7.6 7.6 0 0 1 0 10.8"/>"#;
    MUTED = r#"<path d="M4 9.7v4.6h3.4L12 18.2V5.8L7.4 9.7zM16 9.7l4.6 4.6M20.6 9.7 16 14.3"/>"#;
    AUDIO = r#"<path d="M4.5 10v4M8.3 7v10M12 4.5v15M15.7 8v8M19.5 10.5v3"/>"#;
    SUBTITLES = r#"<rect x="3.5" y="5.5" width="17" height="13" rx="2.2"/><path d="M7 11h4M14 11h3M7 14.8h6.5M16.5 14.8h.5"/>"#;
    CHAPTERS = r#"<path d="M9 6.500h11M9 12h11M9 17.500h11M4.500 6.500h.01M4.500 12h.01M4.500 17.500h.01"/>"#;
    PLAYLIST = r#"<path d="M4 6.500h12M4 11h12M4 15.500h6.500M17.500 13v7M14 16.500h7"/>"#;
    UP = r#"<path d="M12 18.500V6M6.500 11.300 12 5.800l5.500 5.500"/>"#;
    DOWN = r#"<path d="M12 5.500V18M6.500 12.700 12 18.200l5.500-5.500"/>"#;
    TRAILER = r#"<path d="M4 10.500h16V18a1.500 1.500 0 0 1-1.500 1.500h-13A1.500 1.500 0 0 1 4 18zM4 10.500 3.300 7.400l15.600-3.700.7 3-15.600 3.800M8 6.300l2.300 2.700M13 5.100l2.300 2.700"/>"#;
    MUSIC = r#"<circle cx="7.500" cy="17" r="2.700"/><circle cx="17" cy="15" r="2.700"/><path d="M10.200 17V6.700l9.500-2V15"/>"#;
    MIX = r#"<circle cx="12" cy="12" r="2"/><path d="M8.200 15.800a5.400 5.400 0 0 1 0-7.600M15.800 8.200a5.400 5.400 0 0 1 0 7.600M5.500 18.500a9.200 9.200 0 0 1 0-13M18.500 5.500a9.200 9.200 0 0 1 0 13"/>"#;
    LIVE = r#"<rect x="3.5" y="8" width="17" height="11" rx="2"/><path d="m8.500 3.800 3.500 4 3.500-4M8 13.500h.01M11 13.500h5"/>"#;
    RECORD = r#"<circle cx="12" cy="12" r="7.800"/><circle cx="12" cy="12" r="2.800" fill="currentColor"/>"#;
    LEFT = r#"<path d="M14.500 6 8.500 12l6 6"/>"#;
    RIGHT = r#"<path d="m9.500 6 6 6-6 6"/>"#;
    CAST = r#"<path d="M4 9.500V7a1.500 1.500 0 0 1 1.500-1.500h13A1.500 1.500 0 0 1 20 7v10a1.500 1.500 0 0 1-1.500 1.500H13.500M4 13a5.500 5.500 0 0 1 5.500 5.500M4 16.500a2 2 0 0 1 2 2"/>"#;
    TOGETHER = r#"<circle cx="9" cy="8.500" r="3.200"/><path d="M3 18.500c0-3.300 2.700-5.300 6-5.300s6 2 6 5.300M15.500 5.700a3.200 3.200 0 0 1 0 5.600M17.500 13.600c2.100.7 3.500 2.400 3.500 4.900"/>"#;
    KEYS = r#"<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10h.01M10.300 10h.01M13.700 10h.01M17 10h.01M8 14.300h8"/>"#;
    ERASE = r#"<path d="M8.500 5.500H19a1.500 1.500 0 0 1 1.500 1.500v10a1.500 1.500 0 0 1-1.500 1.500H8.500L3 12zM11.500 9.500l5 5M16.500 9.500l-5 5"/>"#;
    CLOSE = r#"<path d="m6.500 6.500 11 11M17.500 6.500l-11 11"/>"#;
    SHUFFLE = r#"<path d="M4 7h2.500c1.500 0 2.800.8 3.600 2l3.300 5.900c.8 1.300 2.100 2.100 3.600 2.100H20M4 17h2.500c1.500 0 2.800-.8 3.600-2M13.500 9.100c.8-1.300 2-2.100 3.500-2.100h3M17.500 4.300 20.200 7l-2.700 2.700M17.500 14.300l2.700 2.700-2.700 2.700"/>"#;
    REPEAT = r#"<path d="M4.500 11.500V10A3.500 3.500 0 0 1 8 6.500h11M16.300 3.700 19.200 6.500l-2.900 2.800M19.500 12.500V14a3.500 3.500 0 0 1-3.500 3.500H5M7.700 20.300 4.800 17.500l2.900-2.800"/>"#;
    REPEAT_ONE = r#"<path d="M4.500 11.500V10A3.500 3.500 0 0 1 8 6.500h11M16.300 3.700 19.200 6.500l-2.900 2.800M19.500 12.500V14a3.500 3.500 0 0 1-3.500 3.500H5M7.700 20.300 4.800 17.500l2.900-2.800M10.900 10.700l1.500-.9v4.400"/>"#;
    QUEUE = r#"<path d="M4.500 6.500h15M4.500 11.500h8.500M4.500 16.500h6.500"/><path d="M16 12.300v6.400l4.800-3.200z"/>"#;
    SPEED = r#"<path d="M5.6 18a8.5 8.5 0 1 1 12.8 0M12 13.5l3.8-4.6"/>"#;
    FULL = r#"<path d="M4.5 9V4.5H9M15 4.5h4.5V9M19.5 15v4.5H15M9 19.5H4.5V15"/>"#;
    WINDOWED = r#"<path d="M9 4.5V9H4.5M19.5 9H15V4.5M15 19.5V15h4.5M4.5 15H9v4.5"/>"#;
    OFFLINE = r#"<path d="M4.5 10.2A12 12 0 0 1 8.6 7.8M12.4 7A12 12 0 0 1 19.5 10.2M7.8 13.8a7 7 0 0 1 4-1.8M12 17.8h.01M4.5 4.5l15 15"/>"#;
    PERSON = r#"<circle cx="12" cy="8.6" r="3.8"/><path d="M4.8 19.6c1-3.6 3.8-5.4 7.2-5.4s6.2 1.8 7.2 5.4"/>"#;
}

icons! {
    PLAY = r#"<path fill="currentColor" d="M7.5 4.9v14.2c0 .8.9 1.3 1.6.9l11-7.1a1 1 0 0 0 0-1.8L9.1 4c-.7-.4-1.6.1-1.6.9z"/>"#;
    PAUSE = r#"<rect fill="currentColor" x="6" y="4.5" width="4.2" height="15" rx="1.3"/><rect fill="currentColor" x="13.8" y="4.5" width="4.2" height="15" rx="1.3"/>"#;
    NEXT = r#"<path fill="currentColor" d="M5 5.6v12.8c0 .8.9 1.3 1.6.8l8.6-6.3a1 1 0 0 0 0-1.7L6.6 4.8C5.900 4.300 5 4.800 5 5.600z"/><rect fill="currentColor" x="17" y="4.700" width="2.600" height="14.600" rx="1.200"/>"#;
    PREVIOUS = r#"<path fill="currentColor" d="M19.600 5.600v12.800c0 .8-.9 1.300-1.600.8l-8.600-6.300a1 1 0 0 1 0-1.700L18 4.800c.7-.5 1.600 0 1.600.800z"/><rect fill="currentColor" x="5" y="4.700" width="2.600" height="14.600" rx="1.200"/>"#;
    HEART_FULL = r#"<path fill="currentColor" d="M12 20.500S3.200 15.400 3.200 9.400A5.100 5.100 0 0 1 12 6a5.100 5.100 0 0 1 8.800 3.400c0 6-8.800 11.100-8.800 11.100z"/>"#;
}
