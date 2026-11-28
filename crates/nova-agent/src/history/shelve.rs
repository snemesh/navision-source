// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Archiving a session the way Claude Desktop archives it, and back: the
//! app keeps `isArchived` in each profile's file of the session
//! (`~/.config/Claude*/claude-code-sessions/<account>/<space>/local_<id>.json`,
//! [`super::desktop`]), and its sidebar shows only the sessions where it is
//! false. Every profile's copy is flipped, so whichever copy stands for the
//! session ([`super::desktop`]'s `standing`) says the same.
//!
//! The file is the app's, not ours: only that one field changes, the rest
//! stays byte for byte when the field is there once (the app writes it so),
//! and the file is replaced whole (`nova_paths::file::write_private`, 0600
//! as the app keeps it). Nothing is deleted. A Claude Desktop that is
//! running keeps its sessions in memory: it shows the change from its next
//! start, and the next time it saves that session it writes its own state
//! back — the Помощник hides what it archived on its own side too
//! (`nova_brain::shelf`). Back from the archive, the session also leaves the
//! space's `archived-sessions.idx`, the app's hint of what it may load late.
//!
//! Blocks on the disk: call it off the window's thread.

use super::desktop::ClaudeDesktop;
use std::{io, path::Path};

/// The app's hint of archived sessions in a space folder.
const HINT: &str = "archived-sessions.idx";

/// What setting the archive did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Shelved {
    /// Files of the session found, in every profile.
    pub found: usize,
    /// Files that said otherwise and were written.
    pub written: usize,
}

impl ClaudeDesktop {
    /// Set `isArchived` to `archived` in every profile's file of CLI session
    /// `cli_id`. No file of it: nothing found, no error (a session Claude
    /// Desktop never ran). The first file that cannot be written is the error.
    pub fn set_archived(&self, cli_id: &str, archived: bool) -> io::Result<Shelved> {
        let mut done = Shelved::default();
        if cli_id.is_empty() {
            return Ok(done);
        }
        for path in self.files().0 {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            // A cheap look first: hundreds of files, one of them its.
            if !contains(&bytes, cli_id.as_bytes()) {
                continue;
            }
            let Ok(serde_json::Value::Object(record)) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            if record.get("cliSessionId").and_then(|v| v.as_str()) != Some(cli_id) {
                continue;
            }
            done.found += 1;
            if record.get("isArchived").and_then(|v| v.as_bool()).unwrap_or(false) == archived {
                continue;
            }
            let flipped = flip(&bytes, archived).unwrap_or_else(|| {
                let mut record = record.clone();
                record.insert("isArchived".into(), archived.into());
                serde_json::to_vec(&record).unwrap_or_default()
            });
            nova_paths::file::write_private(&path, &flipped)?;
            done.written += 1;
            if !archived {
                let id = record.get("sessionId").and_then(|v| v.as_str()).unwrap_or_default();
                if let Some(space) = path.parent() {
                    unhint(space, id);
                }
            }
        }
        Ok(done)
    }
}

/// The file with its one `"isArchived":<bool>` set to `archived`, the rest
/// as it was; `None` when the field is not there exactly once.
fn flip(bytes: &[u8], archived: bool) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let key = "\"isArchived\":";
    if text.matches(key).count() != 1 {
        return None;
    }
    let at = text.find(key)? + key.len();
    let rest = &text[at..];
    let tail = rest.strip_prefix("true").or_else(|| rest.strip_prefix("false"))?;
    let new = if archived { "true" } else { "false" };
    let out = format!("{}{new}{tail}", &text[..at]);
    // What we wrote must read as the app's record with the field changed.
    let back: serde_json::Value = serde_json::from_str(&out).ok()?;
    (back.get("isArchived").and_then(|v| v.as_bool()) == Some(archived)).then(|| out.into_bytes())
}

/// Take session `id` (`local_…`) out of the hint in `space`, when it is there.
fn unhint(space: &Path, id: &str) {
    let path = space.join(HINT);
    let Ok(bytes) = std::fs::read(&path) else { return };
    let Ok(serde_json::Value::Object(mut hint)) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return };
    let Some(serde_json::Value::Array(ids)) = hint.get_mut("archived") else { return };
    let before = ids.len();
    ids.retain(|v| v.as_str() != Some(id));
    if ids.len() == before {
        return;
    }
    let Ok(text) = serde_json::to_vec(&hint) else { return };
    if let Err(err) = nova_paths::file::write_private(&path, &text) {
        tracing::warn!(%err, path = %path.display(), "history: Claude Desktop's archive hint is not updated");
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::SessionApp;

    fn space(dir: &Path, profile: &str) -> std::path::PathBuf {
        dir.join(profile).join(super::super::desktop::SESSIONS).join("acct").join("space")
    }

    #[test]
    fn a_session_is_archived_in_every_profile_and_nothing_else_changes() {
        let dir = std::env::temp_dir().join(format!("nova-history-shelve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = r#"{"sessionId":"local_a","cliSessionId":"cli-a","cwd":"/p/NovaOS","lastActivityAt":5,"isArchived":false,"title":"Отклик","spawnSeed":{"x":1}}"#;
        let other = r#"{"sessionId":"local_b","cliSessionId":"cli-b","cwd":"/p","isArchived":false,"title":"про cli-a"}"#;
        for profile in ["Claude", "Claude-2"] {
            std::fs::create_dir_all(space(&dir, profile)).unwrap();
            std::fs::write(space(&dir, profile).join("local_a.json"), a).unwrap();
            std::fs::write(space(&dir, profile).join("local_b.json"), other).unwrap();
        }
        // A copy that never had the field.
        std::fs::write(space(&dir, "Claude-2").join("local_a.json"), r#"{"sessionId":"local_a","cliSessionId":"cli-a","lastActivityAt":5}"#).unwrap();
        let mut app = ClaudeDesktop::in_config(&dir);
        assert!(!app.list().sessions["cli-a"].filed.hidden);
        let done = app.set_archived("cli-a", true).unwrap();
        assert_eq!(done, Shelved { found: 2, written: 2 }, "every profile's copy");
        let first = std::fs::read_to_string(space(&dir, "Claude").join("local_a.json")).unwrap();
        assert_eq!(first, a.replace("\"isArchived\":false", "\"isArchived\":true"), "only the field, byte for byte");
        assert_eq!(std::fs::read_to_string(space(&dir, "Claude").join("local_b.json")).unwrap(), other, "another session's file is untouched");
        assert!(app.list().sessions["cli-a"].filed.hidden, "the app's reading sees it archived");
        assert_eq!(app.set_archived("cli-a", true).unwrap(), Shelved { found: 2, written: 0 }, "already archived: nothing written");
        assert_eq!(app.set_archived("cli-none", true).unwrap(), Shelved::default(), "a session the app never ran");
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(space(&dir, "Claude").join("local_a.json")).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600, "as the app keeps its files");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn back_from_the_archive_it_leaves_the_apps_hint() {
        let dir = std::env::temp_dir().join(format!("nova-history-unshelve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = space(&dir, "Claude");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::write(s.join("local_a.json"), r#"{"sessionId":"local_a","cliSessionId":"cli-a","isArchived":true}"#).unwrap();
        std::fs::write(s.join(HINT), r#"{"v":1,"archived":["local_a","local_z"]}"#).unwrap();
        let mut app = ClaudeDesktop::in_config(&dir);
        assert_eq!(app.set_archived("cli-a", false).unwrap().written, 1);
        assert!(!app.list().sessions["cli-a"].filed.hidden);
        let hint: serde_json::Value = serde_json::from_slice(&std::fs::read(s.join(HINT)).unwrap()).unwrap();
        assert_eq!(hint, serde_json::json!({ "v": 1, "archived": ["local_z"] }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_field_is_flipped_in_place_only_when_it_is_there_once() {
        assert_eq!(flip(br#"{"a":1,"isArchived":true,"b":2}"#, false).unwrap(), br#"{"a":1,"isArchived":false,"b":2}"#);
        assert_eq!(flip(br#"{"isArchived":false,"x":{"isArchived":false}}"#, true), None, "twice: the whole record is written instead");
        assert_eq!(flip(br#"{"a":1}"#, true), None);
    }
}
