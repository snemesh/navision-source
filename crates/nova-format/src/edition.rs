// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Rust edition a file is written in, as `cargo fmt` finds it: the
//! `edition` of the nearest `Cargo.toml` with a package, or the
//! workspace's when the package takes it from there (`edition.workspace =
//! true`). A package that names none is 2015, Cargo's default; a file in
//! no package at all gets [`LOOSE`].

use std::path::Path;
use toml_edit::{DocumentMut, Item};

/// The edition of a `.rs` file outside any package (a script, a snippet).
pub const LOOSE: &str = "2021";

/// The edition of the file at `path`.
pub fn of(path: Option<&Path>) -> String {
    path.and_then(Path::parent).and_then(find).unwrap_or_else(|| LOOSE.to_string())
}

fn manifest(dir: &Path) -> Option<DocumentMut> {
    std::fs::read_to_string(dir.join("Cargo.toml")).ok()?.parse().ok()
}

fn find(dir: &Path) -> Option<String> {
    let (at, doc) = dir.ancestors().find_map(|d| Some((d, manifest(d)?)).filter(|(_, m)| m.get("package").is_some()))?;
    match doc.get("package").and_then(|p| p.get("edition")) {
        None => Some("2015".into()),
        Some(Item::Value(v)) if v.as_str().is_some() => v.as_str().map(str::to_string),
        // `edition.workspace = true`: the workspace's, further up (or here).
        Some(_) => at.ancestors().find_map(|d| manifest(d)?.get("workspace")?.get("package")?.get("edition")?.as_str().map(str::to_string)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_edition_comes_from_the_package_or_its_workspace() {
        let d = std::env::temp_dir().join(format!("nova-format-edition-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("ws/crates/a/src/bin")).unwrap();
        fs::create_dir_all(d.join("ws/crates/b/src")).unwrap();
        fs::create_dir_all(d.join("old/src")).unwrap();
        fs::create_dir_all(d.join("loose")).unwrap();
        fs::write(d.join("ws/Cargo.toml"), "[workspace]\nmembers = [\"crates/*\"]\n[workspace.package]\nedition = \"2024\"\n").unwrap();
        fs::write(d.join("ws/crates/a/Cargo.toml"), "[package]\nname = \"a\"\nedition.workspace = true\n").unwrap();
        fs::write(d.join("ws/crates/b/Cargo.toml"), "[package]\nname = \"b\"\nedition = \"2018\"\n").unwrap();
        fs::write(d.join("old/Cargo.toml"), "[package]\nname = \"old\"\n").unwrap();
        assert_eq!(of(Some(&d.join("ws/crates/a/src/bin/main.rs"))), "2024", "from the workspace");
        assert_eq!(of(Some(&d.join("ws/crates/b/src/lib.rs"))), "2018", "the package's own");
        assert_eq!(of(Some(&d.join("old/src/lib.rs"))), "2015", "none named: Cargo's default");
        assert_eq!(of(Some(&d.join("loose/x.rs"))), LOOSE);
        assert_eq!(of(None), LOOSE);
        fs::remove_dir_all(d).unwrap();
    }
}
