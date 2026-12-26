//! The languages the interface speaks.
//!
//! English stands in the code, right where it is shown, and is what every other language is looked
//! up by. A language is one file in `lang`; `lang/README.md` says what goes into it. A text that a
//! file leaves out shows in English, so a language is of use before it is complete.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

/// One of the forms a text with a number in it takes. English has two of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Plurals {
    /// The number changes nothing, as in Japanese.
    None,
    /// One, and any other: English, German, Spanish.
    #[default]
    One,
    /// None and one go together, as in French.
    ZeroOne,
    /// One, a few, and many, as in Russian.
    EastSlavic,
    Polish,
    Czech,
    /// None, one, two, a few, many, and the rest.
    Arabic,
}

impl Plurals {
    fn form(self, n: usize) -> usize {
        let (tens, ones) = (n % 100, n % 10);
        let few = (2..=4).contains(&ones) && !(12..=14).contains(&tens);
        match self {
            Self::None => 0,
            Self::One => usize::from(n != 1),
            Self::ZeroOne => usize::from(n > 1),
            Self::EastSlavic if ones == 1 && tens != 11 => 0,
            Self::Polish if n == 1 => 0,
            Self::EastSlavic | Self::Polish => {
                if few {
                    1
                } else {
                    2
                }
            }
            Self::Czech => match n {
                1 => 0,
                2..=4 => 1,
                _ => 2,
            },
            Self::Arabic => match (n, tens) {
                (0..=2, _) => n,
                (_, 3..=10) => 3,
                (_, 11..) => 4,
                _ => 5,
            },
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Text {
    One(String),
    Forms(Vec<String>),
}

#[derive(serde::Deserialize)]
pub(crate) struct Language {
    /// Its two letters, or those and a region: `de`, `pt-BR`.
    pub code: String,
    /// What it calls itself.
    pub name: String,
    #[serde(default)]
    plurals: Plurals,
    texts: HashMap<String, Text>,
}

/// Every language but English.
pub(crate) fn all() -> &'static [Language] {
    static ALL: LazyLock<Vec<Language>> = LazyLock::new(|| {
        // Whether they can be read is tested; a damaged one is only missing.
        FILES.iter().filter_map(|f| serde_json::from_str(f).ok()).collect()
    });
    &ALL
}

thread_local! {
    // The interface is all on one thread. Tests have one each, and may differ.
    static NOW: Cell<Option<&'static Language>> = const { Cell::new(None) };
}

/// Changes the language for everything shown from now on. Empty is the system's.
pub(crate) fn speak(code: &str) {
    let system = || sys_locale::get_locale().unwrap_or_default();
    let wanted = if code.is_empty() { system() } else { code.to_owned() };
    NOW.set(find(all(), &wanted));
}

/// The very one, else one that differs only by region. None is English.
fn find<'a>(all: &'a [Language], wanted: &str) -> Option<&'a Language> {
    let wanted = wanted.replace('_', "-").to_lowercase();
    let short = |code: &str| code.split('-').next().unwrap_or_default().to_owned();
    let is = |l: &&Language| l.code.to_lowercase() == wanted;
    let near = |l: &&Language| short(&l.code.to_lowercase()) == short(&wanted);
    all.iter().find(is).or_else(|| all.iter().find(near))
}

/// `text` in the language spoken now.
pub(crate) fn tr(text: &str) -> &str {
    match NOW.get().and_then(|l| l.texts.get(text)) {
        Some(Text::One(said)) if !said.is_empty() => said,
        _ => text,
    }
}

/// Marks a text in a table, which can't be translated yet: that is for whoever shows it.
pub(crate) const fn later(text: &'static str) -> &'static str {
    text
}

/// Puts values where a text names them: `{name}`.
pub(crate) fn fill(text: &str, with: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((name, after)) = after.split_once('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        if let Some((_, value)) = with.iter().find(|w| w.0 == name) {
            out.push_str(&value.to_string());
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A text about a number, in the form that number takes. `{n}` stands for it.
pub(crate) fn count(one: &str, many: &str, n: usize) -> String {
    let said = NOW.get().and_then(|l| match l.texts.get(many)? {
        Text::One(said) => Some(said),
        Text::Forms(forms) => forms.get(l.plurals.form(n)).or(forms.last()),
    });
    let text = match said {
        Some(said) if !said.is_empty() => said,
        _ if n == 1 => one,
        _ => many,
    };
    fill(text, &[("n", &n)])
}

/// A translated text with values in it: `trf!("Resume {what}", what = name)`.
macro_rules! trf {
    ($text:literal $(, $name:ident = $value:expr)+ $(,)?) => {
        $crate::lang::fill($crate::lang::tr($text), &[$((stringify!($name), &$value)),+])
    };
}
pub(crate) use trf;

/// A made-up language that marks everything it is asked for, to find what never asks.
#[cfg(test)]
pub(crate) fn speak_marked(texts: impl IntoIterator<Item = String>) {
    let marked = |t: &str| Text::One(format!("‹{t}›"));
    let texts = texts.into_iter().map(|t| (t.clone(), marked(&t))).collect();
    let made = Language { code: "xx".into(), name: "Marked".into(), plurals: Plurals::None, texts };
    NOW.set(Some(Box::leak(Box::new(made))));
}

#[cfg(test)]
#[path = "../examples/texts.rs"]
pub(crate) mod texts;

#[cfg(test)]
mod tests {
    use super::*;

    fn made(code: &str, plurals: &str, texts: &str) -> Language {
        let file = format!(r#"{{"code": "{code}", "name": "Test", "plurals": "{plurals}", "texts": {texts}}}"#);
        serde_json::from_str(&file).unwrap()
    }

    #[test]
    fn what_a_language_lacks_stays_english() {
        assert_eq!(tr("Play"), "Play");
        assert_eq!(count("{n} title", "{n} titles", 1), "1 title");
        assert_eq!(count("{n} title", "{n} titles", 3), "3 titles");
        let texts = r#"{"Play": "Hra", "{n} titles": ["{n} titul", "{n} tituly", "{n} titulu"], "Resume {what}": "{what}: dal", "Stop": ""}"#;
        NOW.set(Some(Box::leak(Box::new(made("cs", "czech", texts)))));
        assert_eq!([tr("Play"), tr("Pause"), tr("Stop")], ["Hra", "Pause", "Stop"]);
        assert_eq!(trf!("Resume {what}", what = "S1 {E2}"), "S1 {E2}: dal", "values are left as they are");
        assert_eq!([1, 3, 5].map(|n| count("{n} title", "{n} titles", n)), ["1 titul", "3 tituly", "5 titulu"]);
        NOW.set(None);
    }

    #[test]
    fn numbers_take_the_form_their_language_gives_them() {
        let forms = |p: Plurals, n: &[usize]| n.iter().map(|n| p.form(*n)).collect::<Vec<_>>();
        assert_eq!(forms(Plurals::One, &[0, 1, 2]), [1, 0, 1]);
        assert_eq!(forms(Plurals::ZeroOne, &[0, 1, 2]), [0, 0, 1]);
        assert_eq!(forms(Plurals::EastSlavic, &[1, 2, 5, 11, 12, 21, 22]), [0, 1, 2, 2, 2, 0, 1]);
        assert_eq!(forms(Plurals::Polish, &[1, 2, 5, 21, 22]), [0, 1, 2, 2, 1]);
        assert_eq!(forms(Plurals::Arabic, &[0, 1, 2, 5, 11, 100]), [0, 1, 2, 3, 4, 5]);
    }

    /// The names in curly brackets, sorted.
    fn places(text: &str) -> Vec<&str> {
        let mut out: Vec<_> = text.split('{').skip(1).filter_map(|p| Some(p.split_once('}')?.0)).collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn the_template_has_every_text() {
        let now = std::fs::read_to_string(texts::folder().join("template.json")).unwrap_or_default();
        assert!(
            now.replace("\r\n", "\n") == texts::template(),
            "texts have changed; write them again with: cargo run -p jellyvision-ui --example texts"
        );
        assert!(texts::texts().len() > 500, "the texts aren't found in the code any more");
    }

    #[test]
    fn languages_fit_the_texts() {
        let known = texts::texts();
        for file in FILES {
            let l: Language = serde_json::from_str(file).unwrap_or_else(|e| panic!("{e} in:\n{file:.200}"));
            assert!(!l.code.is_empty() && !l.name.is_empty(), "a language needs its code and its name");
            let forms = (0..200).map(|n| l.plurals.form(n)).max().unwrap_or(0) + 1;
            for (text, said) in &l.texts {
                let at = format!("{}: {text:?}", l.code);
                let counts = *known.get(text).unwrap_or_else(|| panic!("{at} isn't a text of the interface"));
                let all = match said {
                    Text::One(said) => std::slice::from_ref(said),
                    Text::Forms(all) => {
                        assert!(counts, "{at} has no number in it, so it needs no forms");
                        assert!(all.len() == forms || all.iter().all(String::is_empty), "{at} needs {forms} forms");
                        all
                    }
                };
                for said in all.iter().filter(|s| !s.is_empty()) {
                    // A form for one may leave the number out.
                    let fits = places(said) == places(text) || counts && places(said).is_empty();
                    assert!(fits, "{at} has other names in curly brackets");
                }
            }
        }
    }

    #[test]
    fn a_language_is_found_by_what_the_system_calls_it() {
        let all = [made("pt-BR", "one", "{}"), made("de", "one", "{}")];
        let found = |code: &str| find(&all, code).map(|l| l.code.as_str());
        assert_eq!(
            [found("de-AT"), found("pt_BR"), found("pt"), found("en-GB")],
            [Some("de"), Some("pt-BR"), Some("pt-BR"), None]
        );
    }
}
