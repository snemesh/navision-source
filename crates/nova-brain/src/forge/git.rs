// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Vcs`] over git: the same `git` the «Изменения» pane reads with
//! ([`crate::changes::git::Git`]), here to commit, branch and push.
//!
//! Each call is a `git` process on the caller's thread (a worker of
//! [`super::view`]) and is waited for while it lives: a commit hook that
//! runs the tests or a push of a big branch on a slow line is legitimate
//! work, so there is no timeout. git never waits for a person here: its
//! stdin is empty and `GIT_TERMINAL_PROMPT=0` makes a push without saved
//! credentials fail with words instead of asking on a terminal nobody sees.

use super::author::{Author, Scope};
use super::{Fault, Repo, Vcs};
pub use crate::changes::git::Git;
use crate::changes::git::line;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

impl Git {
    /// Run git in `dir`, `input` on its stdin; its output, or why it failed.
    fn run(&self, dir: &Path, args: &[&str], input: Option<&str>) -> Result<Vec<u8>, Fault> {
        // A host's branch is committed and pushed by its agent, there: `gh` is this computer's.
        if dir.to_str().and_then(crate::remote::of).is_some() {
            return Err(Fault::NotHere);
        }
        let mut c = self.command(dir, args);
        c.env("GIT_TERMINAL_PROMPT", "0").stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            c.stdin(Stdio::piped());
        }
        let mut child = c.spawn().map_err(|e| Fault::from_spawn("git", &e))?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // git reads its message whole before it writes anything.
            let _ = stdin.write_all(text.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| Fault::Failed(format!("git: {e}")))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(Fault::from_stderr("git", &out.stderr))
        }
    }

    fn count(&self, root: &Path, range: &str) -> Option<u32> {
        self.run(root, &["rev-list", "--count", range], None).ok().and_then(|o| line(&o).parse().ok())
    }
}

impl Vcs for Git {
    fn repo(&self, dir: &Path) -> Result<Repo, Fault> {
        let root = PathBuf::from(line(&self.run(dir, &["rev-parse", "--show-toplevel"], None)?));
        let (branch, detached) = match self.run(&root, &["symbolic-ref", "--short", "-q", "HEAD"], None) {
            Ok(b) => (line(&b), false),
            Err(_) => (line(&self.run(&root, &["rev-parse", "--short", "HEAD"], None).unwrap_or_default()), true),
        };
        let base = self.base(&root);
        let dirty = changed(&self.run(&root, &["status", "--porcelain", "-z", "--untracked-files=normal"], None)?);
        let ahead = base.as_deref().and_then(|b| self.count(&root, &format!("{b}..HEAD"))).unwrap_or(0);
        let unpushed = if detached { None } else { self.count(&root, "@{upstream}..HEAD") };
        let remote = self.run(&root, &["remote"], None).is_ok_and(|o| !o.is_empty());
        let short = base.map(|b| b.strip_prefix("origin/").unwrap_or(&b).to_string());
        // No commit yet: nothing to wait checks for.
        let commit = self.run(&root, &["rev-parse", "HEAD"], None).map(|o| line(&o)).unwrap_or_default();
        Ok(Repo { root, branch, detached, base: short, dirty, ahead, unpushed, remote, commit })
    }

    fn commit(&self, root: &Path, message: &str) -> Result<String, Fault> {
        self.run(root, &["add", "-A"], None)?;
        self.run(root, &["commit", "-q", "-F", "-"], Some(message))?;
        Ok(line(&self.run(root, &["rev-parse", "--short", "HEAD"], None)?))
    }

    fn branch(&self, root: &Path, name: &str) -> Result<(), Fault> {
        self.run(root, &["switch", "-c", name], None).map(drop)
    }

    fn push(&self, root: &Path, branch: &str) -> Result<(), Fault> {
        // A whole refspec: a branch named like an option is never read as one.
        let refspec = format!("HEAD:refs/heads/{branch}");
        self.run(root, &["push", "-u", "origin", &refspec], None).map(drop)
    }

    fn author(&self, root: &Path) -> Author {
        // Unset is an exit of 1: an empty half.
        let get = |key| self.run(root, &["config", "--get", key], None).map(|o| line(&o)).unwrap_or_default();
        Author { name: get("user.name"), email: get("user.email") }
    }

    fn set_author(&self, root: &Path, author: &Author, scope: Scope) -> Result<(), Fault> {
        // `git config` writes through a lock file renamed into place: a
        // config is never left half written.
        let at = match scope {
            Scope::Repo => "--local",
            Scope::Global => "--global",
        };
        self.run(root, &["config", at, "user.name", &author.name], None)?;
        self.run(root, &["config", at, "user.email", &author.email], None).map(drop)
    }
}

/// How many paths `git status --porcelain -z` lists. A rename or copy
/// carries its old path as the next record, which is not counted.
fn changed(out: &[u8]) -> usize {
    let mut n = 0;
    let mut records = out.split(|b| *b == 0).filter(|r| !r.is_empty());
    while let Some(r) = records.next() {
        n += 1;
        if matches!(r.first(), Some(b'R' | b'C')) {
            records.next();
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn status_counts_paths_not_records() {
        assert_eq!(changed(b" M a.rs\0R  new.rs\0old.rs\0?? n.txt\0"), 3);
        assert_eq!(changed(b""), 0);
    }

    /// A repository with a bare `origin` of its own: commit, branch, push.
    #[test]
    fn commits_branches_and_pushes() {
        let dir = std::env::temp_dir().join(format!("nova-brain-forge-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let env = [("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@t"), ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@t")];
        let sh = |cmd: &str| Command::new("sh").arg("-c").arg(cmd).current_dir(&dir).envs(env).status().is_ok_and(|s| s.success());
        if !sh("git init -q --bare origin.git && git init -q -b main w && cd w && git config user.name t && git config user.email t@t && git remote add origin ../origin.git && echo a > a && git add a && git commit -qm one && git push -q origin main && git remote set-head origin main") {
            eprintln!("no git here: skipped");
            return;
        }
        let w = dir.join("w");
        let git = Git::default();
        let r = git.repo(&w).unwrap();
        assert_eq!((r.branch.as_str(), r.base.as_deref(), r.dirty, r.ahead, r.remote), ("main", Some("main"), 0, 0, true));
        assert!(r.on_base());
        std::fs::write(w.join("a"), "b\n").unwrap();
        std::fs::write(w.join("new"), "n\n").unwrap();
        assert_eq!(git.repo(&w).unwrap().dirty, 2);
        git.branch(&w, "sn/x").unwrap();
        let id = git.commit(&w, "Change a\n\nAnd add new.").unwrap();
        assert!(!id.is_empty());
        let r = git.repo(&w).unwrap();
        assert_eq!((r.branch.as_str(), r.dirty, r.ahead, r.unpushed), ("sn/x", 0, 1, None), "committed, never pushed");
        git.push(&w, "sn/x").unwrap();
        assert_eq!(git.repo(&w).unwrap().unpushed, Some(0), "pushed and tracking");
        let msg = Command::new("git").args(["log", "-1", "--format=%B"]).current_dir(&w).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&msg.stdout).trim(), "Change a\n\nAnd add new.");
        assert!(git.commit(&w, "nothing").is_err(), "nothing to commit is an error");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository whose git knows nobody: the commit fails with
    /// [`Fault::NoAuthor`]; the author set here makes it go, and the
    /// user's own config is never touched.
    #[test]
    fn an_author_set_for_the_repository_lets_the_commit_go() {
        let dir = std::env::temp_dir().join(format!("nova-brain-forge-author-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let home = dir.join("home");
        // No user config, no system config, no name from the passwd entry's
        // host: git has nothing to guess from.
        let script = dir.join("git");
        let wrapper = format!("#!/bin/sh\nunset GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL EMAIL\nHOME='{0}' XDG_CONFIG_HOME='{0}' GIT_CONFIG_NOSYSTEM=1 exec git \"$@\"\n", home.display());
        std::fs::write(&script, wrapper).unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let git = Git { program: script };
        let ok = Command::new("git").args(["init", "-q", "-b", "main", "w"]).current_dir(&dir).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("no git here: skipped");
            return;
        }
        let w = dir.join("w");
        std::fs::write(w.join("a"), "a\n").unwrap();
        assert_eq!(git.author(&w), Author::default());
        match git.commit(&w, "one") {
            Err(Fault::NoAuthor) => {}
            // A host whose name makes a valid address lets git guess one: nothing to set then.
            other => {
                eprintln!("git guessed an author here ({other:?}): skipped");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        }
        let me = Author { name: "Тест".into(), email: "t@example.com".into() };
        git.set_author(&w, &me, Scope::Repo).unwrap();
        assert_eq!(git.author(&w), me);
        assert!(!home.join(".gitconfig").exists(), "this repository only");
        assert!(!git.commit(&w, "one").unwrap().is_empty());
        let by = Command::new("git").args(["log", "-1", "--format=%an <%ae>"]).current_dir(&w).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&by.stdout).trim(), "Тест <t@example.com>");
        git.set_author(&w, &me, Scope::Global).unwrap();
        assert!(std::fs::read_to_string(home.join(".gitconfig")).unwrap().contains("t@example.com"), "every repository: the user's file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
