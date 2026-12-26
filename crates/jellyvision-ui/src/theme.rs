use crate::lang::later;
use jellyvision_core::ThemeName;
use rune::{Color, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color,
    /// Panels, menus and empty artwork.
    pub raised: Color,
    pub line: Color,
    pub text: Color,
    pub soft: Color,
    pub faint: Color,
    pub accent: Color,
    pub on_accent: Color,
}

pub const THEMES: [(ThemeName, &str); 4] = [
    (ThemeName::Midnight, later("Midnight")),
    (ThemeName::Oled, later("Pure black")),
    (ThemeName::Ember, later("Ember")),
    (ThemeName::Daylight, later("Daylight")),
];

pub fn theme(name: ThemeName) -> Theme {
    let make = |dark, bg, raised, text: u32, accent, on_accent| {
        let text = Color::srgb(text);
        Theme {
            dark,
            bg: Color::srgb(bg),
            raised: Color::srgb(raised),
            line: text.alpha(if dark { 0.1 } else { 0.14 }),
            text,
            soft: text.alpha(if dark { 0.72 } else { 0.76 }),
            faint: text.alpha(if dark { 0.54 } else { 0.62 }),
            accent: Color::srgb(accent),
            on_accent: Color::srgb(on_accent),
        }
    };
    match name {
        ThemeName::Midnight => make(true, 0x0B0F15, 0x18202B, 0xF1F3F2, 0x7ADCC4, 0x04211A),
        ThemeName::Oled => make(true, 0x000000, 0x161616, 0xF5F5F5, 0xF5F5F5, 0x000000),
        ThemeName::Ember => make(true, 0x140E0B, 0x261B15, 0xF8EFE7, 0xFF9166, 0x2B0F02),
        ThemeName::Daylight => make(false, 0xF3F4F1, 0xFFFFFF, 0x14191A, 0x12624F, 0xFFFFFF),
    }
}

/// Type sizes. Big text is set tighter, small text a little heavier.
pub mod font {
    use super::TextStyle;
    pub const HERO: TextStyle = TextStyle::new(52.0, 680.0).tracking(-1.3).lh(55.0);
    pub const HERO_SMALL: TextStyle = TextStyle::new(34.0, 680.0).tracking(-0.7).lh(38.0);
    pub const PAGE: TextStyle = TextStyle::new(30.0, 660.0).tracking(-0.5);
    pub const HEADING: TextStyle = TextStyle::new(19.0, 620.0).tracking(-0.15);
    pub const BODY: TextStyle = TextStyle::new(15.0, 420.0).lh(23.0);
    pub const BUTTON: TextStyle = TextStyle::new(15.0, 600.0);
    pub const CARD: TextStyle = TextStyle::new(14.0, 560.0);
    pub const META: TextStyle = TextStyle::new(13.0, 480.0);
    pub const TIME: TextStyle = TextStyle::new(13.5, 520.0).features("'tnum' 1");
    pub const CODE: TextStyle = TextStyle::new(38.0, 640.0).tracking(6.0).features("'tnum' 1");
}
