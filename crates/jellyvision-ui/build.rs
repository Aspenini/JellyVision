//! Collects the files in `lang`, so that adding a language is adding a file.

use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=lang");
    let from = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("lang");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&from)
        .map(|all| all.filter_map(|f| Some(f.ok()?.path())).collect::<Vec<_>>())
        .unwrap_or_default();
    files.retain(|f| f.extension().is_some_and(|e| e == "json") && f.file_stem().is_some_and(|n| n != "template"));
    files.sort();
    let mut out = String::from("const FILES: &[&str] = &[\n");
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        writeln!(out, "    include_str!({:?}),", file.display().to_string()).expect("writing to a string");
    }
    out.push_str("];\n");
    let to = Path::new(&std::env::var("OUT_DIR").expect("set by cargo")).join("languages.rs");
    std::fs::write(to, out).expect("the build folder can be written to");
}
