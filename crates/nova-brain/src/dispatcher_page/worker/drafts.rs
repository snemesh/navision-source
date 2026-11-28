// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Unsaved rules kept on this computer until they are saved: a closed window or an old service loses nothing.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

/// One scope's unsaved text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub at_ms: i64,
    pub rules: Option<String>,
    pub project: Option<String>,
    /// The saved texts the kept ones were written over: restored over a
    /// newer text, a save shows the conflict (#1720). `None`: kept by an
    /// older build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules_base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_base: Option<String>,
}

pub type Drafts = BTreeMap<String, Kept>;

pub fn path() -> PathBuf { nova_paths::xdg::state_home().join("nova").join("dispatcher-drafts.json") }

/// Every scope's kept draft; an unreadable file is left alone and reads as none.
pub fn read(file: &Path) -> Result<Drafts, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Drafts::new()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Keep `kept` for `scope` (`None`: saved, forget it). Read-modify-write on the form's one worker.
pub fn keep(file: &Path, scope: &str, kept: Option<Kept>) -> Result<(), String> {
    let mut all = read(file)?;
    match kept { Some(k) if k.rules.is_some() || k.project.is_some() => { all.insert(scope.into(), k); } _ => { all.remove(scope); } }
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    nova_paths::file::write_private(file, text.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_draft_survives_until_it_is_saved() {
        let dir = std::env::temp_dir().join(format!("nova-dispatcher-drafts-{}", std::process::id()));
        let file = dir.join("drafts.json");
        assert!(read(&file).unwrap().is_empty());
        let kept = Kept { at_ms: 1, rules: Some("Проверяй CI".into()), project: None, ..Kept::default() };
        keep(&file, "project:nova", Some(kept.clone())).unwrap();
        keep(&file, "defaults", Some(Kept { at_ms: 2, rules: Some("Общие".into()), project: None, ..Kept::default() })).unwrap();
        assert_eq!(read(&file).unwrap()["project:nova"], kept);
        keep(&file, "project:nova", None).unwrap();
        let left = read(&file).unwrap();
        assert!(!left.contains_key("project:nova") && left.contains_key("defaults"));
        std::fs::write(&file, "{broken").unwrap();
        assert!(keep(&file, "defaults", None).is_err(), "a broken file is not overwritten");
        let _ = std::fs::remove_dir_all(dir);
    }
}
