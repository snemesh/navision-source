// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The machine's facts kept between launches, so that a new Помощник
//! window shows the hints of the last gathering at once instead of
//! changing them a few hundred ms after it opened (`apt list` alone takes
//! ~150 ms): what macOS does with a window's last state. One small file in
//! the user's cache, written whole (`write_private`: project names are in
//! it) by the gathering thread, read by the next one; never on the window's
//! thread.

use super::Facts;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Facts read back, and how long ago they were gathered.
#[derive(Debug, PartialEq)]
pub(super) struct Kept {
    pub facts: Facts,
    pub age: Duration,
}

/// `$XDG_CACHE_HOME/nova/brain-hints.json`.
pub(super) fn path() -> PathBuf {
    nova_paths::xdg::cache_home().join("nova").join("brain-hints.json")
}

/// The facts kept at `path` for the projects in `projects`, as of `now`;
/// none for another folder, a missing or unreadable file, or a clock that
/// went back.
pub(super) fn read(path: &Path, projects: &Path, now: SystemTime) -> Option<Kept> {
    parse(&std::fs::read_to_string(path).ok()?, projects, now)
}

/// Keep `facts` of `projects`, gathered at `now`. A failure is only logged:
/// the next window gathers again.
pub(super) fn write(path: &Path, projects: &Path, facts: &Facts, now: SystemTime) {
    if let Err(err) = nova_paths::file::write_private(path, render(projects, facts, now).as_bytes()) {
        tracing::debug!(%err, path = %path.display(), "hints not kept");
    }
}

fn render(projects: &Path, f: &Facts, now: SystemTime) -> String {
    let at = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    json!({
        "projects": projects.to_string_lossy(),
        "at": at,
        "failed": f.failed,
        "upgradable": f.upgradable,
        "disks": f.disks,
        "dirty": f.dirty,
        "load": f.load,
    })
    .to_string()
}

fn parse(text: &str, projects: &Path, now: SystemTime) -> Option<Kept> {
    let v: Value = serde_json::from_str(text).ok()?;
    if v.get("projects")?.as_str()? != projects.to_string_lossy() {
        return None;
    }
    let at = UNIX_EPOCH + Duration::from_secs(v.get("at")?.as_u64()?);
    let age = now.duration_since(at).ok()?;
    let strings = |key: &str| -> Option<Vec<String>> { v.get(key)?.as_array()?.iter().map(|s| s.as_str().map(str::to_string)).collect() };
    let pairs = |key: &str| -> Option<Vec<(String, u64)>> {
        v.get(key)?.as_array()?.iter().map(|p| Some((p.get(0)?.as_str()?.to_string(), p.get(1)?.as_u64()?))).collect()
    };
    let facts = Facts {
        failed: strings("failed")?,
        upgradable: v.get("upgradable")?.as_u64()? as usize,
        disks: pairs("disks")?.into_iter().map(|(m, p)| (m, p.min(100) as u8)).collect(),
        dirty: pairs("dirty")?.into_iter().map(|(n, c)| (n, c as usize)).collect(),
        load: v.get("load")?.as_f64()? as f32,
    };
    Some(Kept { facts, age })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { failed: vec!["nginx.service".into()], upgradable: 23, disks: vec![("/".into(), 93)], dirty: vec![("NovaOS".into(), 3)], load: 0.5 }
    }

    #[test]
    fn facts_come_back_as_kept_with_their_age() {
        let at = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let text = render(Path::new("/home/me/projects"), &facts(), at);
        let kept = parse(&text, Path::new("/home/me/projects"), at + Duration::from_secs(90)).unwrap();
        assert_eq!(kept, Kept { facts: facts(), age: Duration::from_secs(90) });
        assert!(parse(&text, Path::new("/elsewhere"), at).is_none(), "another folder's projects are not these");
        assert!(parse(&text, Path::new("/home/me/projects"), at - Duration::from_secs(1)).is_none(), "a clock that went back");
        assert!(parse("{\"projects\":\"/home/me/projects\"}", Path::new("/home/me/projects"), at).is_none(), "half a file");
    }

    #[test]
    fn kept_on_disk_and_read_back() {
        let dir = std::env::temp_dir().join(format!("nova-hints-{}", std::process::id()));
        let path = dir.join("nova").join("brain-hints.json");
        let now = SystemTime::now();
        write(&path, Path::new("/p"), &facts(), now);
        assert_eq!(read(&path, Path::new("/p"), now).map(|k| k.facts), Some(facts()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
