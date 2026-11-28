// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The zoom a window kept before it lived in the settings file:
//! `~/.config/nova/zoom.json` (`{"nova-brain": 1.25}`, PR 968). A window
//! that finds its zoom only there takes it, asks the compositor to keep it
//! in the settings, and the app's line leaves the old file once kept
//! (the file goes with its last line).

use std::{collections::BTreeMap, path::Path};

/// The old file, by the settings file's folder.
pub(crate) fn path(settings: &Path) -> std::path::PathBuf {
    settings.with_file_name("zoom.json")
}

/// `app_id`'s zoom in the old file's text.
pub(crate) fn of(text: &str, app_id: &str) -> Option<f64> {
    let map = serde_json::from_str::<BTreeMap<String, f64>>(text).ok()?;
    map.get(app_id).copied().map(nova_settings::zoom::sane)
}

/// The old file's text without `app_id`; `None` when nothing is left.
fn without(text: &str, app_id: &str) -> Option<String> {
    let mut map = serde_json::from_str::<BTreeMap<String, f64>>(text).unwrap_or_default();
    map.remove(app_id);
    (!map.is_empty()).then(|| serde_json::to_string_pretty(&map).unwrap_or_default())
}

/// `app_id`'s zoom is in the settings now: out of the old file. Called
/// off the window's thread ([`super::keeper`]).
pub(crate) fn forget(file: &Path, app_id: &str) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    if of(&text, app_id).is_none() {
        return;
    }
    let done = match without(&text, app_id) {
        Some(rest) => nova_paths::file::write_atomic(file, rest.as_bytes()),
        None => std::fs::remove_file(file),
    };
    match done {
        Ok(()) => tracing::info!(app_id, file = %file.display(), "zoom: the old file's line is in the settings now"),
        Err(err) => tracing::warn!(%err, app_id, file = %file.display(), "zoom: the old file stays"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_old_file() {
        assert_eq!(of("{\n  \"nova-brain\": 1.25\n}", "nova-brain"), Some(1.25));
        assert_eq!(of(r#"{"nova-files":0.9}"#, "nova-brain"), None);
        assert_eq!(of("not json", "nova-brain"), None);
        assert_eq!(path(Path::new("/h/.config/nova/settings.json")), Path::new("/h/.config/nova/zoom.json"));
    }

    #[test]
    fn the_line_leaves_and_the_file_with_the_last() {
        let rest = without(r#"{"nova-brain":1.25,"nova-files":0.9}"#, "nova-brain").unwrap();
        assert_eq!(of(&rest, "nova-files"), Some(0.9));
        assert_eq!(of(&rest, "nova-brain"), None);
        assert_eq!(without(r#"{"nova-brain":1.25}"#, "nova-brain"), None);
    }

    #[test]
    fn forget_leaves_other_apps() {
        let dir = std::env::temp_dir().join(format!("nova-zoom-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("zoom.json");
        std::fs::write(&file, r#"{"nova-brain":1.25,"nova-files":0.9}"#).unwrap();
        forget(&file, "nova-brain");
        assert_eq!(of(&std::fs::read_to_string(&file).unwrap(), "nova-files"), Some(0.9));
        forget(&file, "nova-files");
        assert!(!file.exists(), "the last line takes the file");
        forget(&file, "nova-files");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
