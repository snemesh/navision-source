// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Saved speed tests: the last result of each drive as JSON in
//! `$XDG_CACHE_HOME/nova/disks/bench/<serial or id>.json`, so the speed
//! tile still shows it after a restart. Bounded: one file per drive, and
//! only the newest [`KEEP`] drives are kept. Blocking; callers use a thread.

use super::BenchResult;
use crate::model::Drive;
use std::io;
use std::path::{Path, PathBuf};

/// How many drives' results are kept; older files go.
pub const KEEP: usize = 64;

/// Where results are saved; `None` without a home.
pub fn dir() -> Option<PathBuf> {
    Some(nova_paths::xdg::cache_home().join("nova/disks/bench"))
}

/// The file name of a drive's result: its serial number, else the last
/// part of its id, with anything but letters, digits, `.`, `_` and `-` as `_`.
pub fn key(drive: &Drive) -> String {
    let raw = if drive.serial.trim().is_empty() { drive.id.as_str().rsplit('/').next().unwrap_or("") } else { drive.serial.trim() };
    let key: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
    if key.is_empty() || key.starts_with('.') { format!("drive{key}") } else { key }
}

/// Saves `result` as `key`'s, replacing the one before (written aside and
/// renamed, so a crash never leaves half a file), then drops the oldest
/// files past [`KEEP`].
pub fn save(dir: &Path, key: &str, result: &BenchResult) -> io::Result<()> {
    let json = serde_json::to_vec(result).map_err(io::Error::other)?;
    nova_paths::file::write_atomic(&dir.join(format!("{key}.json")), &json)?;
    let mut files = entries(dir);
    if files.len() > KEEP {
        files.sort_by_key(|(_, _, t)| std::cmp::Reverse(*t));
        for (path, _, _) in files.split_off(KEEP) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

/// Result files in `dir`: path, key, modification time.
fn entries(dir: &Path) -> Vec<(PathBuf, String, std::time::SystemTime)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.flatten()
        .filter_map(|e| {
            let path = e.path();
            let key = path.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            let time = e.metadata().ok()?.modified().ok()?;
            Some((path, key, time))
        })
        .collect()
}

/// Every saved result (the newest [`KEEP`]); unreadable files are skipped.
pub fn load_all(dir: &Path) -> Vec<(String, BenchResult)> {
    let mut files = entries(dir);
    files.sort_by_key(|(_, _, t)| std::cmp::Reverse(*t));
    files.truncate(KEEP);
    files
        .into_iter()
        .filter_map(|(path, key, _)| {
            let bytes = std::fs::read(&path).ok()?;
            Some((key, serde_json::from_slice(&bytes).ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::Sample;
    use crate::model::ObjectId;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-bench-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn keys_are_safe_file_names() {
        let d = |serial: &str, id: &str| Drive { serial: serial.into(), id: ObjectId::new(id), ..Drive::default() };
        assert_eq!(key(&d("WZ00EXAK", "x")), "WZ00EXAK");
        assert_eq!(key(&d(" ", "/org/freedesktop/UDisks2/drives/WD_BLACK_SN7100")), "WD_BLACK_SN7100");
        assert_eq!(key(&d("a/b c", "")), "a_b_c");
        assert_eq!(key(&d("", "")), "drive");
        assert_eq!(key(&d("..", "")), "drive..");
    }

    #[test]
    fn saves_replaces_and_loads() {
        let dir = tmp("save");
        let mut r = BenchResult { when: 1, size: 10, sample_size: 1, read: vec![Sample { offset: 0, rate: 5.0 }], ..BenchResult::default() };
        save(&dir, "A", &r).unwrap();
        r.when = 2;
        save(&dir, "A", &r).unwrap();
        save(&dir, "B", &r).unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let mut all = load_all(&dir);
        all.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(all.iter().map(|(k, r)| (k.as_str(), r.when)).collect::<Vec<_>>(), [("A", 2), ("B", 2)]);
        assert!(!dir.join(".A.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(load_all(&dir).is_empty(), "no folder: nothing saved");
    }

    #[test]
    fn keeps_a_bounded_number() {
        let dir = tmp("keep");
        let r = BenchResult::default();
        for i in 0..KEEP + 5 {
            save(&dir, &format!("d{i}"), &r).unwrap();
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_folder_follows_xdg() {
        // Read only: whatever the environment says, it ends in nova/disks/bench.
        if let Some(d) = dir() {
            assert!(d.ends_with("nova/disks/bench"));
        }
    }
}
