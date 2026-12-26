//! Writes `lang/template.json`: every text of the interface, for whoever translates it.
//!
//! `cargo run -p jellyvision-ui --example texts`
//!
//! It reads the code, where each text stands inside `tr`, `trf!`, `count` or `later`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("lang")
}

/// Every text, and whether it is one that a number changes.
pub fn texts() -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).expect("the code is there").flatten() {
            let (path, name) = (file.path(), file.file_name());
            if path.is_dir() {
                folders.push(path);
            } else if name != "tests.rs" && name != "lang.rs" {
                let code = std::fs::read_to_string(path).expect("code is text").replace("\r\n", "\n");
                // Tests stand last in a file.
                collect(code.split("#[cfg(test)]\nmod tests {").next().unwrap_or_default(), &mut out);
            }
        }
    }
    out
}

fn collect(code: &str, out: &mut BTreeMap<String, bool>) {
    let mut rest = code;
    // The last word before an opening bracket, if nothing but the bracket is between.
    let mut before = String::new();
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |n| &rest[n..]);
        } else if rest.starts_with("'\"'") {
            rest = &rest[3..];
        } else if c == '"' {
            let (text, after) = literal(&rest[1..]);
            rest = after;
            match before.as_str() {
                "tr(" | "trf!(" | "later(" => drop(out.entry(text).or_insert(false)),
                "count(" => {
                    // After the text for one comes the text for more, which it goes by.
                    let next = rest.trim_start().strip_prefix(',').map(str::trim_start);
                    let Some(next) = next.and_then(|n| n.strip_prefix('"')) else { continue };
                    let (many, after) = literal(next);
                    rest = after;
                    out.insert(many, true);
                }
                _ => {}
            }
            before.clear();
        } else {
            // `tr(`, and then perhaps a new line.
            if !(c.is_whitespace() && before.ends_with('(')) {
                if before.ends_with('(') || !(c.is_alphanumeric() || matches!(c, '_' | '!' | '(')) {
                    before.clear();
                }
                if c.is_alphanumeric() || matches!(c, '_' | '!' | '(') {
                    before.push(c);
                }
            }
            rest = &rest[c.len_utf8()..];
        }
    }
}

/// What a string in the code says, and the code behind it.
fn literal(code: &str) -> (String, &str) {
    let mut out = String::new();
    let mut chars = code.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (out, &code[at + 1..]),
            '\\' => match chars.next().map(|c| c.1) {
                Some('n') => out.push('\n'),
                // A long one, going on in the next line.
                Some('\n') => {
                    while chars.clone().next().is_some_and(|c| c.1.is_whitespace()) {
                        chars.next();
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    (out, "")
}

pub fn template() -> String {
    let texts: serde_json::Map<String, serde_json::Value> = texts()
        .into_iter()
        .map(|(text, counts)| (text, if counts { serde_json::json!(["", ""]) } else { serde_json::json!("") }))
        .collect();
    let texts = serde_json::to_string_pretty(&texts).expect("texts are JSON").replace("\n", "\n  ");
    format!("{{\n  \"code\": \"\",\n  \"name\": \"\",\n  \"plurals\": \"one\",\n  \"texts\": {texts}\n}}\n")
}

#[allow(dead_code)]
fn main() {
    let to = folder().join("template.json");
    std::fs::write(&to, template()).expect("the folder can be written to");
    println!("{} texts are in {}", texts().len(), to.display());
}
