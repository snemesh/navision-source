// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The files of a chat's folder for `@` in the draft: listed on a short
//! thread of their own when `@` is first typed in that folder (and again
//! when the list is older than [`STALE`]), never on the window's. The
//! walk is bounded — so deep, so many, the usual heavy folders left out —
//! and the list ends with the thread. [`fn@matches`] ranks them for a query.

use crate::Waker;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// How deep the walk goes below the folder.
const DEPTH: usize = 6;
/// How many files and folders it keeps at most.
const MOST: usize = 20_000;
/// Folders nobody means with `@`: builds, packages, caches.
const SKIP: [&str; 7] = ["target", "node_modules", "__pycache__", "venv", "dist", "build", "snap"];
/// A list older than this is walked again when `@` is typed anew.
const STALE: Duration = Duration::from_secs(30);

/// The walked list of one folder: paths relative to it, folders with a
/// trailing `/`, the shallow first.
#[derive(Default)]
pub struct FileIndex {
    folder: Option<String>,
    list: Arc<Vec<String>>,
    walking: Option<Receiver<Vec<String>>>,
    walked: Option<Instant>,
}

impl FileIndex {
    /// The list of `folder` is wanted: walk it unless it is fresh or being
    /// walked. `wake` wakes the window when it is done.
    pub fn want(&mut self, folder: &str, wake: &Waker) {
        let same = self.folder.as_deref() == Some(folder);
        let fresh = self.walked.is_some_and(|at| at.elapsed() < STALE);
        if same && (self.walking.is_some() || fresh) {
            return;
        }
        if !same {
            self.list = Arc::default();
        }
        self.folder = Some(folder.to_string());
        let (tx, rx) = channel();
        let (root, wake) = (PathBuf::from(folder), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-files", wake, move || {
            let _ = tx.send(walk(&root));
        });
        self.walking = spawned.is_ok().then_some(rx);
    }

    /// Take in a finished walk. True when the list changed.
    pub fn pump(&mut self) -> bool {
        let Some(rx) = &self.walking else { return false };
        match rx.try_recv() {
            Ok(list) => {
                self.list = Arc::new(list);
                self.walking = None;
                self.walked = Some(Instant::now());
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.walking = None;
                false
            }
        }
    }

    /// Whether the folder is being walked and nothing is listed yet.
    pub fn loading(&self) -> bool {
        self.walking.is_some() && self.list.is_empty()
    }

    pub fn list(&self) -> &[String] {
        &self.list
    }
}

/// The files and folders under `root`, breadth first, bounded.
fn walk(root: &Path) -> Vec<String> {
    if root.to_str().and_then(crate::remote::of).is_some() {
        return crate::remote::files::walk(root, DEPTH, MOST, &SKIP);
    }
    let mut out = Vec::new();
    let mut queue = VecDeque::from([(root.to_path_buf(), 0)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<(String, bool, PathBuf)> = read
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let is_dir = e.file_type().ok()?.is_dir();
                Some((name, is_dir, e.path()))
            })
            .filter(|(name, is_dir, _)| !name.starts_with('.') && !(*is_dir && SKIP.contains(&name.as_str())))
            .collect();
        entries.sort();
        for (_, is_dir, path) in entries {
            let Ok(rel) = path.strip_prefix(root) else { continue };
            let rel = rel.to_string_lossy();
            out.push(if is_dir { format!("{rel}/") } else { rel.into_owned() });
            if out.len() >= MOST {
                return out;
            }
            if is_dir && depth + 1 < DEPTH {
                queue.push_back((path, depth + 1));
            }
        }
    }
    out
}

/// The paths of `list` that `query` names, the best first, `most` of them:
/// a name that starts with it, then a name that has it, then a path that
/// has it, then its letters in order; shorter paths first within each.
/// An empty query: the first (the shallowest) of the list.
pub fn matches<'a>(list: &'a [String], query: &str, most: usize) -> Vec<&'a str> {
    let q = query.to_lowercase();
    if q.is_empty() {
        return list.iter().take(most).map(String::as_str).collect();
    }
    let mut scored: Vec<(u8, usize, &str)> = list
        .iter()
        .filter_map(|p| {
            let lower = p.to_lowercase();
            let name = lower.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let score = if name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if lower.contains(&q) {
                2
            } else if in_order(&lower, &q) {
                3
            } else {
                return None;
            };
            Some((score, p.len(), p.as_str()))
        })
        .collect();
    scored.sort();
    scored.into_iter().take(most).map(|(_, _, p)| p).collect()
}

/// Whether the letters of `q` come in `s` in their order.
fn in_order(s: &str, q: &str) -> bool {
    let mut letters = s.chars();
    q.chars().all(|c| letters.any(|l| l == c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_start_with_the_query_come_first() {
        let list: Vec<String> = ["Cargo.toml", "crates/", "crates/nova-brain/", "crates/nova-brain/src/lib.rs", "docs/SYSTEM-BRAIN.md", "src/brainy.rs"].map(String::from).to_vec();
        assert_eq!(matches(&list, "brain", 5), ["src/brainy.rs", "crates/nova-brain/", "docs/SYSTEM-BRAIN.md", "crates/nova-brain/src/lib.rs"]);
        assert_eq!(matches(&list, "cgt", 5), ["Cargo.toml"], "letters in order");
        assert_eq!(matches(&list, "", 2), ["Cargo.toml", "crates/"], "the shallowest");
    }

    #[test]
    fn the_walk_is_breadth_first_and_leaves_heavy_folders_out() {
        let dir = std::env::temp_dir().join(format!("nova-brain-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["src/deep", "target/debug", ".git", "node_modules/x"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in ["README.md", "src/main.rs", "src/deep/a.rs", "target/debug/bin", ".git/HEAD"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        assert_eq!(walk(&dir), ["README.md", "src/", "src/deep/", "src/main.rs", "src/deep/a.rs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
