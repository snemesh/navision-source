// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The build of a worktree: `target/` of a Cargo project, gigabytes a
//! worktree, made again by the next build. Weighed and removed on the
//! threads that tidy and free space, never on the actor.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// `dir`'s `target/`, when `dir` is a Cargo project that has one.
pub(in crate::hub) fn build_dir(dir: &Path) -> Option<PathBuf> {
    let target = dir.join("target");
    (dir.join("Cargo.toml").is_file() && target.is_dir()).then_some(target)
}

/// The bytes `path` holds on the disk, hard links counted once (`du -sb`:
/// a build's files are linked a lot); 0 when it cannot be read.
pub(in crate::hub) fn usage(path: &Path) -> u64 {
    let out = Command::new("du").arg("-sb").arg(path).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Remove `dir`'s build under `lease` ([`super::lease`]): the bytes it
/// held, or why it stayed.
pub(in crate::hub) fn remove_build(lease: &super::Lease, dir: &Path) -> Result<u64, String> {
    let Some(target) = build_dir(dir) else { return Ok(0) };
    lease.covers(&target)?;
    let bytes = usage(&target);
    std::fs::remove_dir_all(&target).map_err(|e| crate::words::tree::build_not_removed(&target.display(), &e))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_target_of_a_cargo_project_is_a_build() {
        let dir = std::env::temp_dir().join(format!("nova-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        assert_eq!(build_dir(&dir), None, "a target without a Cargo.toml is not ours to remove");
        std::fs::write(dir.join("Cargo.toml"), "").unwrap();
        std::fs::write(dir.join("target/debug/x"), vec![0u8; 5000]).unwrap();
        assert_eq!(build_dir(&dir), Some(dir.join("target")));
        assert!(usage(&dir.join("target")) >= 5000);
        let elsewhere = super::super::Lease::for_test(&dir.with_extension("other"));
        assert!(remove_build(&elsewhere, &dir).is_err() && dir.join("target").exists(), "not without a lease on it");
        let lease = super::super::Lease::for_test(&dir);
        assert!(remove_build(&lease, &dir).unwrap() >= 5000);
        assert!(!dir.join("target").exists() && dir.join("Cargo.toml").exists());
        assert_eq!(remove_build(&lease, &dir), Ok(0), "no build: nothing to do");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
