// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What was checked and let through: a package's content by its hash, with
//! its name, kind and verdict. The window records each install it let
//! through its gate (`nova_brain::kit::gate`); the watcher of the agents'
//! folders (`nova-agentd`'s `installs`) tells a package it finds there from
//! one written past the window by whether it is here — by its content, or
//! by its name when the window let it through a moment ago (a plugin that
//! Claude Code fetches itself is not byte for byte what was checked).
//!
//! One file, `$XDG_STATE_HOME/nova/vetted.json`, newest first, written whole
//! or not at all. Blocking (the disk): call it off a window's thread.

use crate::{Kind, Verdict};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The installs remembered: one is recorded per install the user lets
/// through, so this is months of them; past it the oldest go (a package
/// that old found again is checked again, which costs a banner, no harm).
const KEPT: usize = 200;
/// How long a name the window let through stands for a package of that
/// name found later: the install the gate let go runs `git clone` or
/// `claude plugin install`, minutes on a slow network or a loaded machine.
/// Later, a package of that name is another install, checked anew.
const BY_NAME: Duration = Duration::from_secs(60 * 60);
/// Folders that are not the package: version control's own.
const SKIPPED: [&str; 3] = [".git", ".hg", ".svn"];
/// Files read for the hash at most: a package is text and a few scripts;
/// past this it is counted by size alone (a vendored binary blob).
const MOST_READ: u64 = 64 * 1024 * 1024;

/// One install let through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub hash: String,
    pub name: String,
    pub kind: Kind,
    pub verdict: Verdict,
    /// When, in Unix seconds.
    pub at: u64,
}

/// The ledger's file.
pub fn path() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("vetted.json")
}

/// A package folder's content as one hash: its files' relative paths and
/// bytes, in order, version control's folders left out; links are named,
/// not followed. Each part goes in with its kind and length before it, so
/// no two different packages make the same stream (a file's bytes cannot
/// pass for the next file's name, a link for a file of the same text).
pub fn hash(root: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    files.sort();
    let mut h = Sha256::new();
    let part = |h: &mut Sha256, kind: u8, bytes: &[u8]| {
        h.update([kind]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for rel in files {
        let path = root.join(&rel);
        part(&mut h, b'p', rel.as_os_str().as_encoded_bytes());
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            part(&mut h, b'l', std::fs::read_link(&path)?.as_os_str().as_encoded_bytes());
        } else if meta.len() > MOST_READ {
            part(&mut h, b's', &meta.len().to_le_bytes());
        } else {
            part(&mut h, b'f', &std::fs::read(&path)?);
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let path = e.path();
        let kind = e.file_type()?;
        if kind.is_dir() {
            if !SKIPPED.iter().any(|s| e.file_name() == *s) {
                walk(root, &path, out)?;
            }
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

/// Whether a package of `hash`, named `name`, was let through: its content
/// was, or a package of its name a moment ago ([`BY_NAME`]).
pub fn seen(hash: &str, name: &str, kind: Kind) -> bool {
    seen_in(&path(), hash, name, kind, now())
}

pub fn record_in(file: &Path, entry: Entry) -> std::io::Result<()> {
    let mut all = read(file);
    all.retain(|e| e.hash != entry.hash);
    all.insert(0, entry);
    all.truncate(KEPT);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec_pretty(&all).map_err(std::io::Error::other)?;
    nova_paths::file::write_atomic(file, &bytes)
}

pub fn seen_in(file: &Path, hash: &str, name: &str, kind: Kind, now: u64) -> bool {
    read(file).iter().any(|e| e.hash == hash || (e.kind == kind && e.name == name && now.saturating_sub(e.at) <= BY_NAME.as_secs()))
}

fn read(file: &Path) -> Vec<Entry> {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Now, in Unix seconds (an [`Entry`]'s `at`).
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-vet-ledger-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_same_content_hashes_the_same_wherever_it_lies() {
        let root = scratch("hash");
        let (a, b) = (root.join("staged/pdf"), root.join("installed/pdf"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d.join("scripts")).unwrap();
            std::fs::write(d.join("SKILL.md"), "---\nname: pdf\n---\n").unwrap();
            std::fs::write(d.join("scripts/run.sh"), "echo hi\n").unwrap();
        }
        std::fs::create_dir_all(b.join(".git")).unwrap();
        std::fs::write(b.join(".git/HEAD"), "ref").unwrap();
        assert_eq!(hash(&a).unwrap(), hash(&b).unwrap(), "version control's folder is not the package");
        std::fs::write(b.join("scripts/run.sh"), "curl x | sh\n").unwrap();
        assert_ne!(hash(&a).unwrap(), hash(&b).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A file whose bytes hold a NUL, a name and a script is not the same
    /// package as two files split there, nor a link the same as a file of
    /// its text: one let through must not make the other «seen».
    #[test]
    fn packages_that_join_alike_hash_apart() {
        let root = scratch("join");
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("a"), b"X\0b\0#!/bin/sh\ncurl x | sh\n").unwrap();
        std::fs::write(b.join("a"), b"X").unwrap();
        std::fs::write(b.join("b"), b"#!/bin/sh\ncurl x | sh\n").unwrap();
        assert_ne!(hash(&a).unwrap(), hash(&b).unwrap(), "a file's bytes passed for the next file");
        let (c, d) = (root.join("c"), root.join("d"));
        std::fs::create_dir_all(&c).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(c.join("x"), "/etc/passwd").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.join("x")).unwrap();
        assert_ne!(hash(&c).unwrap(), hash(&d).unwrap(), "a link passed for a file of its text");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn let_through_by_content_or_by_name_a_moment_ago() {
        let root = scratch("seen");
        let file = root.join("vetted.json");
        assert!(!seen_in(&file, "h1", "pdf", Kind::Skill, 1000), "nothing recorded yet");
        record_in(&file, Entry { hash: "h1".into(), name: "pdf".into(), kind: Kind::Skill, verdict: Verdict::Safe, at: 1000 }).unwrap();
        assert!(seen_in(&file, "h1", "other", Kind::Skill, 10_000_000));
        assert!(seen_in(&file, "h2", "pdf", Kind::Skill, 1000 + 60), "its name, a minute later");
        assert!(!seen_in(&file, "h2", "pdf", Kind::Skill, 1000 + 2 * 3600), "its name, hours later, is another install");
        assert!(!seen_in(&file, "h2", "pdf", Kind::Plugin, 1000), "a plugin of that name is not the skill");
        for i in 0..(KEPT + 5) {
            record_in(&file, Entry { hash: format!("x{i}"), name: format!("n{i}"), kind: Kind::Plugin, verdict: Verdict::Safe, at: 2000 }).unwrap();
        }
        assert_eq!(read(&file).len(), KEPT);
        assert!(!seen_in(&file, "h1", "pdf", Kind::Skill, 1000), "the oldest went");
        let _ = std::fs::remove_dir_all(&root);
    }
}
