// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The log of phrases (`quick.jsonl`): a line per phrase asked, what it was
//! asked with and what came, rotated at [`LOG_BYTES`] into `.prev.jsonl`.
//! The soul's block (`manner`) is the same for many lines: each line names it
//! by `manner_id`, and the file holds it whole on the first line that names
//! it — after a rotation too, so each of the two files stands alone and
//! nothing beyond them is kept.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Write, path::PathBuf, sync::Mutex};

/// The log grows to this many bytes, then the older half is the file before
/// it (`.prev`): some thousand phrases of context, a few days of talking,
/// read by `scripts/eval-dispatcher`, `nova-eval --quick` and whoever checks
/// the phrases.
const LOG_BYTES: u64 = 2 << 20;
/// Hex letters of a manner's id: enough to tell a few souls apart.
const ID: usize = 12;

pub struct Log {
    path: PathBuf,
    bytes: u64,
    /// The manners the current file holds whole, by id.
    written: Mutex<HashSet<String>>,
}

impl Log {
    /// The log at `path`.
    pub fn at(path: PathBuf) -> Log {
        Log { path, bytes: LOG_BYTES, written: Mutex::default() }
    }

    /// Writes `line`; its `manner`, if any, is named by `manner_id`, the
    /// block itself kept only where the current file does not hold it yet.
    pub fn write(&self, line: &Value) {
        let mut line = line.clone();
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > self.bytes) {
            let _ = std::fs::rename(&self.path, self.path.with_extension("prev.jsonl"));
            written.clear();
        }
        let id = line.get("manner").and_then(Value::as_str).map(manner_id);
        if let (Some(id), Some(obj)) = (&id, line.as_object_mut()) {
            obj.insert("manner_id".into(), Value::from(id.as_str()));
            if written.contains(id) {
                obj.remove("manner");
            }
        }
        let done = std::fs::create_dir_all(self.path.parent().unwrap_or(&self.path))
            .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&self.path))
            .and_then(|mut f| writeln!(f, "{line}"));
        match done {
            // Held whole only once it is on the disk.
            Ok(()) => written.extend(id),
            Err(err) => tracing::debug!(%err, "quick: the log of phrases is not written"),
        }
    }
}

/// The id of a manner: its SHA-256, the first [`ID`] hex letters.
pub fn manner_id(manner: &str) -> String {
    let hex: String = Sha256::digest(manner.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    hex[..ID].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(path: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(path).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// Every line names its manner, and each file holds whole every manner it names: a rotation
    /// cannot leave lines whose manner only an older, gone file held; two talks of one session
    /// with two souls are told apart by the id, not by the order of lines.
    #[test]
    fn each_file_holds_whole_every_manner_its_lines_name() {
        let path = crate::journal::tests::scratch().join("quick.jsonl");
        let log = Log { bytes: 400, ..Log::at(path.clone()) };
        let a = "Характер А. ".repeat(10);
        for turn in 0..8 {
            log.write(&json!({"id": 1, "turn": turn, "manner": a, "phrase": "x"}));
            if turn == 5 {
                log.write(&json!({"id": 1, "turn": turn, "manner": "", "phrase": "y"}));
            }
        }
        let prev = path.with_extension("prev.jsonl");
        assert!(prev.exists(), "rotated");
        for file in [&prev, &path] {
            let lines = lines(file);
            assert!(!lines.is_empty());
            let whole: HashSet<String> = lines.iter().filter_map(|l| l["manner"].as_str()).map(manner_id).collect();
            for l in &lines {
                let id = l["manner_id"].as_str().expect("every line names its manner");
                assert!(whole.contains(id), "{file:?}: {l} names a manner the file does not hold");
            }
            let a_whole = lines.iter().filter(|l| l["manner"].as_str() == Some(a.as_str())).count();
            assert_eq!(a_whole, 1, "{file:?}: held once a file");
        }
        assert_ne!(manner_id(""), manner_id(&a), "another soul, another id");
        assert_eq!(manner_id(&a).len(), ID);
    }
}
