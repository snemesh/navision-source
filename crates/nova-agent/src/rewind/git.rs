// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Checkpoints in git, for a CLI that keeps none of its own.
//!
//! A checkpoint is a tree of everything git sees in the repository (what
//! is tracked and every new file `.gitignore` does not hide), written by
//! `git add -A` + `git write-tree` into a temporary index: the agent's own
//! index, staged changes and branch are never touched, and no commit or
//! ref is made. That is how `git stash create` keeps the worktree without
//! changing it, and how Cline's checkpoints and Aider's undo keep their
//! snapshots in git (shadow trees rather than commits on the user's branch).
//! The temporary index starts as a copy of the real one, so git rehashes
//! only the files that changed.
//!
//! Going back compares the checkpoint's tree with a tree of the files now
//! (`git diff-tree`): files changed or deleted since are written back from
//! the checkpoint through another temporary index (`checkout-index`), files
//! made since are removed. Everything git sees goes back, whoever changed
//! it (the agent's edits, its commands, its subagents, the user); what git
//! ignores and what lies outside the repository does not.
//!
//! Limits: none of time. git runs until it is done — reading a big
//! repository is legitimate work, and it runs on the thread of the CLI's
//! messages (before a message; answers and stops to the CLI do not wait
//! for it) or a thread of its own (a rewind), never the service's. Its trees are loose objects nothing refers to: `git gc` drops
//! them after its prune period (two weeks by default); going back to such a
//! checkpoint says the checkpoint is gone. A big new file `.gitignore` does
//! not hide is stored too (once, by its content, as `git stash -u` would)
//! until that prune: a checkpoint costs what changed, not the repository.

use crate::words::agents as w;
use super::{failed, Rewind};
use crate::event::Rewound;
use std::{
    ffi::OsStr,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

/// What ids of git checkpoints start with.
pub const PREFIX: &str = "git:";

/// What a git rewind covers and what it does not, for the user.
pub fn note() -> &'static str {
    w::git_note()
}

/// Checkpoints of the repository `cwd` is in.
pub struct Git {
    cwd: PathBuf,
}

impl Git {
    pub fn new(cwd: impl Into<PathBuf>) -> Git {
        Git { cwd: cwd.into() }
    }

    /// The repository's top folder and its git folder; `None`: `cwd` is in
    /// none (or git is missing).
    fn repo(&self) -> Option<(PathBuf, PathBuf)> {
        let out = git(&self.cwd).args(["rev-parse", "--show-toplevel", "--absolute-git-dir"]).stderr(Stdio::null()).output().ok()?;
        let text = String::from_utf8(out.stdout).ok().filter(|_| out.status.success())?;
        let mut lines = text.lines();
        Some((lines.next()?.into(), lines.next()?.into()))
    }

    /// A tree of the files as they are now in `top`.
    fn tree(top: &Path, gitdir: &Path) -> io::Result<String> {
        // Seeded with the real index, git rehashes only what changed. A
        // copy taken while the agent's git writes it may be torn: then it
        // starts empty and hashes everything.
        let seeded = Index::new(gitdir, true)?;
        match Self::tree_in(top, &seeded) {
            Ok(tree) => Ok(tree),
            Err(err) if seeded.seeded => {
                tracing::debug!(%err, "a checkpoint from a copy of the index failed; hashing everything");
                Self::tree_in(top, &Index::new(gitdir, false)?)
            }
            Err(err) => Err(err),
        }
    }

    fn tree_in(top: &Path, index: &Index) -> io::Result<String> {
        run(index.git(top).args(["add", "-A", "--", "."]))?;
        let tree = run(index.git(top).arg("write-tree"))?;
        Ok(tree.trim().to_string())
    }
}

impl Rewind for Git {
    fn checkpoint(&self) -> io::Result<Option<String>> {
        let Some((top, gitdir)) = self.repo() else { return Ok(None) };
        Ok(Some(format!("{PREFIX}{}", Self::tree(&top, &gitdir)?)))
    }

    fn owns(&self, checkpoint: &str) -> bool {
        checkpoint.starts_with(PREFIX)
    }

    fn rewind(&self, checkpoint: &str, dry: bool) -> Rewound {
        let Some(then) = checkpoint.strip_prefix(PREFIX).filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_hexdigit())) else {
            return failed(checkpoint, dry, w::not_a_point());
        };
        let Some((top, gitdir)) = self.repo() else { return failed(checkpoint, dry, w::not_in_repo()) };
        if run(git(&top).args(["cat-file", "-e", &format!("{then}^{{tree}}")])).is_err() {
            return failed(checkpoint, dry, w::point_gone());
        }
        let changed = Self::tree(&top, &gitdir).and_then(|now| changes(&top, then, &now));
        let changed = match changed {
            Ok(changed) => changed,
            Err(err) => return failed(checkpoint, dry, w::no_diff(&err.to_string())),
        };
        let files = changed.iter().map(|(_, path)| top.join(path).to_string_lossy().into_owned()).collect();
        let done = Rewound { checkpoint: checkpoint.into(), dry, files, error: None, note: Some(note().into()) };
        if dry || changed.is_empty() {
            return done;
        }
        match put_back(&top, &gitdir, then, &changed) {
            Ok(()) => done,
            Err(err) => Rewound { error: Some(w::partly(&err.to_string())), ..done },
        }
    }
}

/// What differs between trees `then` and `now`: (status, path) with git's
/// letters — `A`: made since, `D`: deleted since, `M`/`T`: changed.
fn changes(top: &Path, then: &str, now: &str) -> io::Result<Vec<(u8, PathBuf)>> {
    // Git emits raw path bytes with -z. Only the display list needs Unicode.
    let out = run_bytes(git(top).args(["diff-tree", "-r", "-z", "--no-renames", "--name-status", then, now]))?;
    let mut parts = out.split(|&byte| byte == 0).filter(|p| !p.is_empty());
    let mut changed = Vec::new();
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        changed.push((status[0], PathBuf::from(OsStr::from_bytes(path))));
    }
    Ok(changed)
}

/// Write back the files of tree `then` that `changed` says differ: new
/// ones are removed first (a file may have become a folder or back), then
/// the rest are written from `then` through a temporary index.
fn put_back(top: &Path, gitdir: &Path, then: &str, changed: &[(u8, PathBuf)]) -> io::Result<()> {
    for (_, path) in changed.iter().filter(|(s, _)| *s == b'A') {
        let at = top.join(path);
        match std::fs::remove_file(&at) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        // Folders the new files made, when they are left empty.
        for dir in at.ancestors().skip(1).take_while(|d| d.starts_with(top) && *d != top) {
            if std::fs::remove_dir(dir).is_err() {
                break;
            }
        }
    }
    let mut paths = Vec::new();
    for (_, path) in changed.iter().filter(|(s, _)| *s != b'A') {
        paths.extend_from_slice(path.as_os_str().as_bytes());
        paths.push(0);
    }
    if paths.is_empty() {
        return Ok(());
    }
    let index = Index::new(gitdir, false)?;
    run(index.git(top).args(["read-tree", then]))?;
    let mut checkout = index.git(top);
    checkout.args(["checkout-index", "-f", "-z", "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = checkout.spawn()?;
    // The list goes from a thread of its own: git may write its errors
    // before it has read all of a long one.
    let mut stdin = child.stdin.take().ok_or_else(|| io::Error::other("no input to git"))?;
    let writer = std::thread::spawn(move || stdin.write_all(&paths));
    let out = child.wait_with_output()?;
    let wrote = writer.join().map_err(|_| io::Error::other("the thread writing to git panicked"))?;
    if !out.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    wrote
}

/// A temporary index in the git folder, removed when dropped.
struct Index {
    path: PathBuf,
    seeded: bool,
}

impl Index {
    /// A new one; `seed`: a copy of the repository's own index when there
    /// is one.
    fn new(gitdir: &Path, seed: bool) -> io::Result<Index> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = gitdir.join(format!("nova-checkpoint-{}-{}.index", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let seeded = seed && std::fs::copy(gitdir.join("index"), &path).is_ok();
        Ok(Index { path, seeded })
    }

    fn git(&self, top: &Path) -> Command {
        let mut c = git(top);
        c.env("GIT_INDEX_FILE", &self.path);
        c
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("index.lock"));
    }
}

/// git in `dir`, with no repository of the environment's and no optional
/// locks: the agent's own git commands must not find `index.lock` taken.
fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).env("GIT_OPTIONAL_LOCKS", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE").stdin(Stdio::null());
    c
}

/// Run `c` to its end: its output, or its error output as the error.
fn run(c: &mut Command) -> io::Result<String> {
    String::from_utf8(run_bytes(c)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn run_bytes(c: &mut Command) -> io::Result<Vec<u8>> {
    let out = c.stderr(Stdio::piped()).output()?;
    if !out.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = git(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-rewind-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        sh(&dir, &["init", "-q"]);
        dir
    }

    #[test]
    fn rewind_preserves_non_utf8_paths() {
        let dir = repo("non-utf8");
        let old = dir.join(OsStr::from_bytes(b"old-\xff.txt"));
        let new = dir.join(OsStr::from_bytes(b"new-\xff.txt"));
        fs::write(&old, "before").unwrap();
        let git = Git::new(&dir);
        let checkpoint = git.checkpoint().unwrap().unwrap();
        fs::write(&old, "after").unwrap();
        fs::write(&new, "new").unwrap();

        let preview = git.rewind(&checkpoint, true);
        assert_eq!(preview.error, None);
        assert_eq!(preview.files.len(), 2);
        assert_eq!(fs::read_to_string(&old).unwrap(), "after");
        let result = git.rewind(&checkpoint, false);
        assert_eq!(result.error, None);
        assert_eq!(fs::read_to_string(&old).unwrap(), "before");
        assert!(!new.exists());
    }

    #[test]
    fn a_rewind_puts_back_what_changed_and_leaves_the_index_and_ignored_files() {
        let dir = repo("back");
        fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        fs::write(dir.join("gone.txt"), "keep me\n").unwrap();
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::write(dir.join("target/build.o"), "1").unwrap();
        sh(&dir, &["add", "a.txt"]);
        let staged = sh(&dir, &["diff", "--cached", "--name-status"]);
        let git = Git::new(dir.join("."));
        let cp = git.checkpoint().unwrap().expect("a repository");
        assert!(cp.starts_with(PREFIX) && git.owns(&cp));
        // The agent works: an edit, a deletion, new files in a new folder, a build.
        fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        fs::create_dir_all(dir.join("src/deep")).unwrap();
        fs::write(dir.join("src/deep/new.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("target/build.o"), "2").unwrap();
        let dry = git.rewind(&cp, true);
        assert_eq!(dry.error, None);
        let mut files: Vec<String> = dry.files.iter().map(|f| f.strip_prefix(&format!("{}/", dir.display())).unwrap_or(f).to_string()).collect();
        files.sort();
        assert_eq!(files, ["a.txt", "gone.txt", "src/deep/new.rs"]);
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "one\ntwo\n", "a dry run changes nothing");
        let done = git.rewind(&cp, false);
        assert_eq!((done.error.as_deref(), done.dry, done.files.len()), (None, false, 3));
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(dir.join("gone.txt")).unwrap(), "keep me\n");
        assert!(!dir.join("src").exists(), "made since: gone, with its empty folders");
        assert_eq!(fs::read_to_string(dir.join("target/build.o")).unwrap(), "2", "what git ignores stays");
        assert_eq!(sh(&dir, &["diff", "--cached", "--name-status"]), staged, "the agent's index is untouched");
        assert!(fs::read_dir(sh(&dir, &["rev-parse", "--absolute-git-dir"]).trim()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with("nova-checkpoint")), "no temporary index left");
        assert!(git.rewind(&cp, true).files.is_empty(), "back where it was");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn outside_a_repository_there_is_no_checkpoint_and_a_lost_one_says_so() {
        let dir = std::env::temp_dir().join(format!("nova-rewind-{}-plain", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // The temporary folder may itself be in no repository: then there is none.
        if Git::new(&dir).repo().is_none() {
            assert_eq!(Git::new(&dir).checkpoint().unwrap(), None);
        }
        let repo = repo("lost");
        let git = Git::new(&repo);
        let lost = git.rewind("git:0123456789abcdef0123456789abcdef01234567", true);
        assert!(lost.error.as_deref().is_some_and(|e| e.contains("больше нет")), "{lost:?}");
        assert!(git.rewind("claude-uuid", true).error.is_some(), "not ours");
        let _ = fs::remove_dir_all(&dir);
        fs::remove_dir_all(&repo).unwrap();
    }
}
