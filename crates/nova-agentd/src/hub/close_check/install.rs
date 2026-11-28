// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether merged work is installed where it runs: the project's own way of
//! deploying, behind [`Installs`]. NovaOS runs from the copy `scripts/promote`
//! put in `/usr/lib/novaos/current` (`docs/ROOT.md`), whose `RELEASE` names
//! the commit it was built from ([`NovaRelease`]); merged work is installed
//! when its commit is that one's ancestor. A project with no way known
//! deploys nothing to look at: its merge is the end.

use std::path::{Path, PathBuf};

/// Where the work of repository `repo` runs once installed.
pub trait Installs: Send + Sync {
    /// The commit installed for `repo`; `None`: it is not installed this
    /// way (nothing to look at), `Err`: it is, but what is there is unknown.
    fn installed(&self, repo: &Path) -> Option<Result<String, String>>;
}

/// NovaOS's installed copy.
pub struct NovaRelease {
    /// The release file of the installed copy.
    pub release: PathBuf,
}

impl Default for NovaRelease {
    fn default() -> Self {
        NovaRelease { release: PathBuf::from("/usr/lib/novaos/current/RELEASE") }
    }
}

impl Installs for NovaRelease {
    fn installed(&self, repo: &Path) -> Option<Result<String, String>> {
        // NovaOS's repository is the one that promotes itself.
        if !repo.join("scripts/promote").is_file() {
            return None;
        }
        Some(match std::fs::read_to_string(&self.release) {
            Ok(text) => sha_of(&text).ok_or_else(|| format!("{} names no commit", self.release.display())),
            Err(err) => Err(format!("{}: {err}", self.release.display())),
        })
    }
}

/// The `sha=` line of a `RELEASE` file.
pub(crate) fn sha_of(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("sha=")).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Whether commit `work` is in commit `installed`, as `repo` knows them.
/// git says «no» by its exit status alone (1), so it is asked directly.
pub(super) fn contains(repo: &Path, installed: &str, work: &str) -> Result<bool, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["merge-base", "--is-ancestor", work, installed])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| crate::words::tree::git_did_not_start(&e))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_names_its_commit() {
        assert_eq!(sha_of("sha=ac8db2e1\ndate=2026-11-14\n").as_deref(), Some("ac8db2e1"));
        assert_eq!(sha_of("date=x\n"), None);
    }

    #[test]
    fn ancestry_is_asked_of_git_and_an_unknown_commit_is_no_answer() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        let first = git(&["rev-parse", "HEAD"]);
        git(&["commit", "-q", "--allow-empty", "-m", "second"]);
        assert_eq!(contains(&dir, "HEAD", &first), Ok(true));
        assert_eq!(contains(&dir, &first, "HEAD"), Ok(false));
        assert!(contains(&dir, "HEAD", "0000000000000000000000000000000000000001").is_err(), "an unknown commit is not a «no»");
    }

    #[test]
    fn only_novaos_is_installed_this_way() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let release = dir.join("RELEASE");
        std::fs::write(&release, "sha=abc\n").unwrap();
        let r = NovaRelease { release };
        assert_eq!(r.installed(&dir), None, "no scripts/promote: another project");
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("scripts/promote"), "").unwrap();
        assert_eq!(r.installed(&dir), Some(Ok("abc".into())));
        let gone = NovaRelease { release: dir.join("none") };
        assert!(matches!(gone.installed(&dir), Some(Err(_))));
    }
}
