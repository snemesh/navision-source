// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An icon theme's directories and the size of the icons in each, from its
//! `index.theme` (`Directories=`, `ScaledDirectories=` and each one's
//! `Size`, `Scale`, `Type`), or guessed from the directory names
//! (`22x22/apps`, `scalable/status`, `status/22`) for a theme a program
//! ships without an index.

use std::{collections::HashMap, path::Path};

/// One directory of a theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dir {
    /// Relative to the theme's directory.
    pub path: String,
    /// Nominal size times scale: the pixels its PNGs have.
    pub px: u32,
    /// `Type=Scalable`: its icons are drawn at any size.
    pub scalable: bool,
}

/// What an `index.theme` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    pub dirs: Vec<Dir>,
}

/// Reads an `index.theme`. Directories listed without a section of their
/// own are guessed from their names.
pub fn parse(text: &str) -> Index {
    let mut sections: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut current = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = Some(name);
            sections.entry(name).or_default();
            continue;
        }
        if let (Some(section), Some((key, value))) = (current, line.split_once('=')) {
            sections.entry(section).or_default().insert(key.trim(), value.trim());
        }
    }
    let head = sections.get("Icon Theme");
    let listed = ["Directories", "ScaledDirectories"].into_iter().filter_map(|k| head.and_then(|h| h.get(k)).copied());
    let mut dirs = Vec::new();
    for path in listed.flat_map(|l| l.split(',')).map(str::trim).filter(|p| !p.is_empty()) {
        if dirs.iter().any(|d: &Dir| d.path == path) {
            continue;
        }
        let dir = match sections.get(path) {
            Some(keys) => {
                let num = |k: &str| keys.get(k).and_then(|v| v.parse::<u32>().ok());
                let Some(size) = num("Size") else { continue };
                let scale = num("Scale").unwrap_or(1).max(1);
                Some(Dir { path: path.to_owned(), px: size * scale, scalable: keys.get("Type") == Some(&"Scalable") })
            }
            None => guess(path),
        };
        dirs.extend(dir);
    }
    Index { dirs }
}

/// A directory's size from its name: any part `48x48`, `48x48@2`, `48`,
/// `48@2x` or `scalable`/`symbolic`; `None` when no part tells.
pub fn guess(path: &str) -> Option<Dir> {
    for part in path.split('/') {
        let (size, scale) = match part.split_once('@') {
            Some((size, scale)) => (size, scale.trim_end_matches('x').parse::<u32>().ok()?.max(1)),
            None => (part, 1),
        };
        if size == "scalable" || size == "symbolic" {
            return Some(Dir { path: path.to_owned(), px: 0, scalable: true });
        }
        let side = size.split_once('x').map_or(size, |(w, h)| if w == h { w } else { "" });
        if let Ok(px) = side.parse::<u32>() {
            return Some(Dir { path: path.to_owned(), px: px * scale, scalable: false });
        }
    }
    None
}

/// A theme directory without an index: its subdirectories two levels
/// down, sized by their names.
pub fn scan(theme: &Path) -> Index {
    let subdirs = |dir: &Path| -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect()
    };
    let mut dirs = Vec::new();
    for first in subdirs(theme) {
        for second in subdirs(&theme.join(&first)) {
            dirs.extend(guess(&format!("{first}/{second}")));
        }
    }
    dirs.sort_by(|a, b| a.path.cmp(&b.path));
    Index { dirs }
}

/// A theme directory's index: `index.theme` when it has one, else scanned.
pub fn load(theme: &Path) -> Index {
    match std::fs::read_to_string(theme.join("index.theme")) {
        Ok(text) => parse(&text),
        Err(_) => scan(theme),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HICOLOR: &str = "\
[Icon Theme]
Name=Hicolor
# a comment
Directories=16x16/apps,48x48/apps,scalable/apps,32x32/status
ScaledDirectories=16x16@2/apps

[16x16/apps]
Size=16
Type=Threshold

[16x16@2/apps]
Size=16
Scale=2
Type=Threshold

[48x48/apps]
Size=48
Type=Fixed

[scalable/apps]
MinSize=1
Size=128
MaxSize=256
Type=Scalable
";

    #[test]
    fn an_index_reads() {
        let index = parse(HICOLOR);
        let got: Vec<_> = index.dirs.iter().map(|d| (d.path.as_str(), d.px, d.scalable)).collect();
        assert_eq!(got, [("16x16/apps", 16, false), ("48x48/apps", 48, false), ("scalable/apps", 128, true), ("32x32/status", 32, false), ("16x16@2/apps", 32, false)]);
    }

    #[test]
    fn names_tell_sizes() {
        assert_eq!(guess("22x22/apps").map(|d| d.px), Some(22));
        assert_eq!(guess("status/22").map(|d| d.px), Some(22), "breeze puts the size last");
        assert_eq!(guess("24x24@2/status").map(|d| d.px), Some(48));
        assert_eq!(guess("status/22@2x").map(|d| d.px), Some(44));
        assert!(guess("scalable/status").unwrap().scalable);
        assert!(guess("symbolic/status").unwrap().scalable);
        assert_eq!(guess("apps/whatever"), None);
        assert_eq!(guess("16x32/apps"), None, "not square");
    }

    #[test]
    fn a_theme_without_index_is_scanned() {
        let root = std::env::temp_dir().join(format!("nova-trayd-theme-{}", std::process::id()));
        for d in ["hicolor/22x22/apps", "hicolor/scalable/status", "hicolor/notes/misc"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let index = load(&root.join("hicolor"));
        let got: Vec<_> = index.dirs.iter().map(|d| (d.path.as_str(), d.px, d.scalable)).collect();
        assert_eq!(got, [("22x22/apps", 22, false), ("scalable/status", 0, true)]);
        std::fs::write(root.join("hicolor/index.theme"), "[Icon Theme]\nDirectories=22x22/apps\n[22x22/apps]\nSize=22\n").unwrap();
        assert_eq!(load(&root.join("hicolor")).dirs.len(), 1, "an index wins over the scan");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
