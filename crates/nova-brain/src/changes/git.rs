// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The git adapter: the session's folder as a branch over its base, the
//! way Claude Code's diff pane and a pull request show it — everything
//! between where the branch left `main` (`git merge-base`) and the files
//! on disk now: commits not in `main`, staged and unstaged changes, new
//! files git does not track yet. On `main` itself that is what is not
//! pushed and not committed.
//!
//! Each call is a `git` process run here, on the caller's thread (the pane
//! runs this on a thread of its own); for a host's folder it runs there,
//! over the window's connection to it ([`crate::remote::link`]). There is no timeout: `git diff` on a
//! large repository or a loaded machine takes what it takes and the pane
//! keeps what it showed until then; a git that never ends holds only this
//! thread. `GIT_OPTIONAL_LOCKS=0` keeps it from taking the index lock the
//! agent's own git may need at the same moment (git(1), as editors run
//! their background `git status`).

use super::{Ask, ChangesSource, Origin, Place, SessionChanges, Unavailable};
use crate::{ChangeKind, FileDiff};
use nova_agent::DIFF_LIMIT;
use std::{
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The empty tree's id: what a repository with no commit yet is compared with.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// How much of one file's `git diff` is read: its hunks are cut at
/// [`DIFF_LIMIT`] (the most the pane draws of a file), and its headers and
/// signs take little more. Past it the pipe is closed and git ends on it;
/// the counts come whole from `--numstat`, so a 1 GB log still says +N.
const READ_LIMIT: u64 = 2 * DIFF_LIMIT as u64;
/// git's own test for a binary file: a NUL in its first 8000 bytes.
const BINARY_PEEK: usize = 8000;

/// `git` in the session's folder.
pub struct Git {
    pub program: PathBuf,
}

impl Default for Git {
    fn default() -> Self {
        Git { program: "git".into() }
    }
}

impl ChangesSource for Git {
    fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable> {
        let top = line(&self.git(&ask.cwd, ["rev-parse", "--show-toplevel"])?);
        // A host's top folder is the host's.
        let root = PathBuf::from(match ask.cwd.to_str().and_then(crate::remote::of) {
            Some(r) => crate::remote::folder(r.host, &top),
            None => top,
        });
        let branch = match self.git(&root, ["symbolic-ref", "--short", "-q", "HEAD"]) {
            Ok(b) => line(&b),
            Err(_) => line(&self.git(&root, ["rev-parse", "--short", "HEAD"])?),
        };
        let base = self.base(&root);
        let from = self.compare_point(&root, base.as_deref());
        let mut files: Vec<FileDiff> = numstat(&self.git(&root, ["diff", "--numstat", "-z", "--no-renames", &from, "--"])?)
            .into_iter()
            .map(|(path, counts)| counted(path, ChangeKind::Update, counts))
            .collect();
        let host = root.to_str().and_then(crate::remote::of);
        // A host's new files are counted there at once, not one connection each.
        let counted_there = host.map(crate::remote::files::new_lines).unwrap_or_default();
        for path in nul_list(&self.git(&root, ["ls-files", "-z", "--others", "--exclude-standard"])?) {
            let counts = match host {
                Some(_) => counted_there.get(&path).map(|n| (*n, 0)),
                None => count_lines(&root.join(&path)),
            };
            files.push(counted(path, ChangeKind::Add, counts));
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let focus = ask.focus.clone().filter(|f| files.iter().any(|x| &x.path == f)).or_else(|| files.first().map(|f| f.path.clone()));
        if let Some(i) = focus.as_ref().and_then(|f| files.iter().position(|x| &x.path == f)) {
            let f = &files[i];
            files[i] = match f.kind {
                ChangeKind::Add if host.is_some() => match crate::remote::files::read(&root.join(&f.path), DIFF_LIMIT as u64) {
                    Ok((text, _)) => new_text(f, text),
                    Err(_) => f.clone(),
                },
                ChangeKind::Add => untracked(&root, f),
                _ => self.hunks(&root, &from, f),
            };
        }
        let short = base.map(|b| b.strip_prefix("origin/").unwrap_or(&b).to_string());
        Ok(SessionChanges { place: Place::Git { root, branch, base: short }, files, hunks_of: focus, from: Origin::Git })
    }
}

impl Git {
    /// `git args` in `dir`: here, or on the host of a host's folder.
    pub(crate) fn command<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, dir: &Path, args: I) -> Command {
        if let Some(r) = dir.to_str().and_then(crate::remote::of) {
            let words: Vec<String> = args.into_iter().map(|a| nova_agent::remote::quote(&a.as_ref().to_string_lossy())).collect();
            return crate::remote::link::command(r, &format!("exec env GIT_OPTIONAL_LOCKS=0 git {}", words.join(" ")));
        }
        let mut c = Command::new(&self.program);
        c.arg("-C").arg(dir).env("GIT_OPTIONAL_LOCKS", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").stdin(Stdio::null());
        c.args(args);
        c
    }

    /// Run git and take its whole output; not a repository, or no git, is
    /// [`Unavailable`].
    pub(crate) fn git<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, dir: &Path, args: I) -> Result<Vec<u8>, Unavailable> {
        let out = self.command(dir, args).output().map_err(|e| Unavailable::Failed(format!("git: {e}")))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("not a git repository") {
            Err(Unavailable::NotHere)
        } else {
            Err(Unavailable::Failed(err.trim().to_string()))
        }
    }

    /// The branch work is compared with: `origin`'s default, else a local
    /// `main` or `master`.
    pub(crate) fn base(&self, root: &Path) -> Option<String> {
        if let Ok(b) = self.git(root, ["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"]) {
            return Some(line(&b));
        }
        ["main", "master"].into_iter().find(|b| self.git(root, ["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).is_ok()).map(Into::into)
    }

    /// Where the branch left `base`; `HEAD` without one; the empty tree
    /// before the first commit.
    fn compare_point(&self, root: &Path, base: Option<&str>) -> String {
        if let Some(mb) = base.and_then(|b| self.git(root, ["merge-base", b, "HEAD"]).ok()) {
            return line(&mb);
        }
        match self.git(root, ["rev-parse", "--verify", "-q", "HEAD"]) {
            Ok(head) => line(&head),
            Err(_) => EMPTY_TREE.into(),
        }
    }

    /// The hunks of a tracked file, read up to [`READ_LIMIT`].
    fn hunks(&self, root: &Path, from: &str, file: &FileDiff) -> FileDiff {
        let path = OsStr::new(&file.path);
        let args = [OsStr::new("diff"), "--no-color".as_ref(), "--no-ext-diff".as_ref(), "--no-textconv".as_ref(), "--no-renames".as_ref(), from.as_ref(), "--".as_ref(), path];
        let mut c = self.command(root, args);
        c.stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut child) = c.spawn() else { return file.clone() };
        let mut text = Vec::new();
        let read = child.stdout.take().map(|out| out.take(READ_LIMIT).read_to_end(&mut text));
        // The pipe is closed here: a git with more to write ends on it.
        let _ = child.wait();
        if read.is_none_or(|r| r.is_err()) {
            return file.clone();
        }
        let truncated = text.len() as u64 >= READ_LIMIT;
        let text = String::from_utf8_lossy(&text);
        let kind = kind_of(&text);
        let d = FileDiff::unified(&file.path, kind, &text, DIFF_LIMIT);
        FileDiff { added: file.added, removed: file.removed, cut: d.cut || truncated, ..d }
    }
}

/// A file the list knows by `--numstat`: no hunks yet.
fn counted(path: String, kind: ChangeKind, counts: Option<(u32, u32)>) -> FileDiff {
    let (added, removed) = counts.unwrap_or((0, 0));
    FileDiff { path, kind, added, removed, ..FileDiff::default() }
}

/// A new file's hunks: its text from the start, all added.
fn untracked(root: &Path, file: &FileDiff) -> FileDiff {
    let mut text = Vec::new();
    match File::open(root.join(&file.path)).and_then(|f| f.take(DIFF_LIMIT as u64).read_to_end(&mut text)) {
        Ok(_) => new_text(file, text),
        Err(_) => file.clone(),
    }
}

/// A new file's hunks from its first [`DIFF_LIMIT`] bytes, `text`.
fn new_text(file: &FileDiff, mut text: Vec<u8>) -> FileDiff {
    if text[..text.len().min(BINARY_PEEK)].contains(&0) {
        return file.clone();
    }
    // Whole lines only.
    if text.len() == DIFF_LIMIT {
        text.truncate(text.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
    }
    let d = FileDiff::whole(&file.path, ChangeKind::Add, &String::from_utf8_lossy(&text), DIFF_LIMIT);
    FileDiff { added: file.added, cut: d.cut || file.added > d.added, ..d }
}

/// The first line of git's answer.
pub(crate) fn line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).lines().next().unwrap_or_default().trim().to_string()
}

/// What `git diff`'s headers say the change is.
fn kind_of(text: &str) -> ChangeKind {
    for l in text.lines().take_while(|l| !l.starts_with("@@")) {
        if l.starts_with("new file mode") {
            return ChangeKind::Add;
        }
        if l.starts_with("deleted file mode") {
            return ChangeKind::Delete;
        }
    }
    ChangeKind::Update
}

/// `git diff --numstat -z --no-renames`: per file `added\tremoved\tpath\0`,
/// `-\t-\tpath\0` for a binary one (no counts).
pub(crate) fn numstat(out: &[u8]) -> Vec<(String, Option<(u32, u32)>)> {
    nul_list(out)
        .into_iter()
        .filter_map(|rec| {
            let mut parts = rec.splitn(3, '\t');
            let (a, r, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some((path.to_string(), a.parse().ok().zip(r.parse().ok())))
        })
        .collect()
}

/// NUL-separated names.
fn nul_list(out: &[u8]) -> Vec<String> {
    out.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect()
}

/// A new file's lines as git counts them (one more for a last line with no
/// newline); `None` for a binary one. Read in pieces, whatever its size.
fn count_lines(path: &Path) -> Option<(u32, u32)> {
    let mut r = BufReader::new(File::open(path).ok()?);
    let (mut lines, mut first, mut last) = (0u32, true, b'\n');
    loop {
        let buf = r.fill_buf().ok()?;
        if buf.is_empty() {
            break;
        }
        if first && buf[..buf.len().min(BINARY_PEEK)].contains(&0) {
            return None;
        }
        first = false;
        lines = lines.saturating_add(buf.iter().filter(|b| **b == b'\n').count() as u32);
        last = buf[buf.len() - 1];
        let n = buf.len();
        r.consume(n);
    }
    Some((lines + u32::from(last != b'\n'), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_reads_counts_binaries_and_odd_names() {
        let out = b"3\t1\tsrc/a.rs\0-\t-\tlogo.png\x000\t5\tdir/with\ttab and space.txt\0";
        assert_eq!(
            numstat(out),
            [("src/a.rs".to_string(), Some((3, 1))), ("logo.png".to_string(), None), ("dir/with\ttab and space.txt".to_string(), Some((0, 5)))]
        );
        assert!(numstat(b"").is_empty());
    }

    #[test]
    fn headers_say_new_and_deleted() {
        assert_eq!(kind_of("diff --git a/x b/x\nnew file mode 100644\n@@ -0,0 +1 @@\n+a\n"), ChangeKind::Add);
        assert_eq!(kind_of("diff --git a/x b/x\ndeleted file mode 100644\n"), ChangeKind::Delete);
        assert_eq!(kind_of("diff --git a/x b/x\n@@ -1 +1 @@\n-new file mode\n"), ChangeKind::Update);
    }

    /// A repository of its own, as the agent leaves one: a commit on
    /// `main`, a branch with a commit, a change not committed and a new file.
    #[test]
    fn a_branch_shows_its_commits_its_changes_and_new_files() {
        let dir = std::env::temp_dir().join(format!("nova-brain-changes-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |cmd: &str| {
            let ok = Command::new("sh").arg("-c").arg(cmd).current_dir(&dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").status();
            ok.is_ok_and(|s| s.success())
        };
        if !sh("git init -q -b main . && printf 'a\\nb\\nc\\n' > a.txt && git add a.txt && git commit -qm one") {
            eprintln!("no git here: skipped");
            return;
        }
        let git = Git::default();
        let ask = |focus: Option<&str>| Ask { cwd: dir.clone(), focus: focus.map(Into::into), edits: vec![] };
        let clean = git.read(&ask(None)).unwrap();
        assert!(clean.files.is_empty() && clean.hunks_of.is_none());
        assert_eq!(clean.place.label(), "main");
        assert!(sh("git checkout -qb sn/x && printf 'a\\nB\\nc\\n' > a.txt && git commit -qam two && printf 'x\\n' > b.txt && git add b.txt && printf 'n1\\nn2' > new.txt"));
        let found = git.read(&ask(None)).unwrap();
        assert_eq!((found.from, found.place.label()), (Origin::Git, "main → sn/x".to_string()));
        let summary: Vec<(&str, u32, u32, ChangeKind)> = found.files.iter().map(|f| (f.path.as_str(), f.added, f.removed, f.kind)).collect();
        assert_eq!(summary, [("a.txt", 1, 1, ChangeKind::Update), ("b.txt", 1, 0, ChangeKind::Update), ("new.txt", 2, 0, ChangeKind::Add)]);
        assert_eq!(found.hunks_of.as_deref(), Some("a.txt"), "the first file's hunks");
        assert_eq!(found.files[0].hunks, "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n", "the commit on the branch is in");
        assert!(found.files[1].hunks.is_empty(), "the others' are read when chosen");
        let b = git.read(&ask(Some("b.txt"))).unwrap();
        assert_eq!((b.file("b.txt").unwrap().kind, b.hunks_of.as_deref()), (ChangeKind::Add, Some("b.txt")), "staged and new");
        let n = git.read(&ask(Some("new.txt"))).unwrap();
        assert_eq!(n.file("new.txt").unwrap().hunks, "@@ -0,0 +1,2 @@\n+n1\n+n2\n", "untracked, read from disk");
        let outside = git.read(&Ask { cwd: std::env::temp_dir().join("nova-brain-no-such-dir"), ..ask(None) });
        assert!(outside.is_err(), "no folder: no answer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A host's branch, read over ssh: `scripts/check-agent-ssh` runs it
    /// with an `ssh` that runs the host's line here.
    #[test]
    #[ignore = "needs the fake ssh of scripts/check-agent-ssh"]
    fn a_hosts_branch_and_files_are_read_there() {
        let dir = std::env::temp_dir().join(format!("nova-brain-host-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let sh = |cmd: &str| {
            let ok = Command::new("sh").arg("-c").arg(cmd).current_dir(&dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").status();
            ok.is_ok_and(|s| s.success())
        };
        assert!(sh("git init -q -b main . && printf 'a\\nb\\n' > a.txt && git add a.txt && git commit -qm one && git checkout -qb sn/x && printf 'a\\nB\\n' > a.txt && printf 'n1\\nn2' > \"it's new.txt\" && echo x > src/m.rs"));
        let host = PathBuf::from(crate::remote::folder("fake", &dir.to_string_lossy()));
        let ask = |focus: Option<&str>| Ask { cwd: host.clone(), focus: focus.map(Into::into), edits: vec![] };
        let found = Git::default().read(&ask(None)).unwrap();
        let summary: Vec<(&str, u32, ChangeKind)> = found.files.iter().map(|f| (f.path.as_str(), f.added, f.kind)).collect();
        assert_eq!(summary, [("a.txt", 1, ChangeKind::Update), ("it's new.txt", 2, ChangeKind::Add), ("src/m.rs", 1, ChangeKind::Add)]);
        assert_eq!(found.files[0].hunks, "@@ -1,2 +1,2 @@\n a\n-b\n+B\n");
        let Place::Git { root, .. } = &found.place else { panic!("{:?}", found.place) };
        assert!(root.to_string_lossy().starts_with("ssh://fake/"), "the host's top folder: {root:?}");
        let n = Git::default().read(&ask(Some("it's new.txt"))).unwrap();
        assert_eq!(n.file("it's new.txt").unwrap().hunks, "@@ -0,0 +1,2 @@\n+n1\n+n2\n", "a new file, read there");
        let mut names = crate::remote::files::list(&host).unwrap();
        names.sort();
        assert_eq!(names, [(".git".into(), true), ("a.txt".into(), false), ("it's new.txt".into(), false), ("src".into(), true)]);
        assert_eq!(crate::remote::files::read(&host.join("a.txt"), 2), Ok((b"a\n".to_vec(), 4)));
        assert_eq!(crate::remote::files::walk(&host, 6, 100, &["target"]), ["a.txt", "it's new.txt", "src/", "src/m.rs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_files_count_as_git_does() {
        let dir = std::env::temp_dir().join(format!("nova-brain-changes-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            count_lines(&dir.join(name))
        };
        assert_eq!(write("a", b"x\ny\n"), Some((2, 0)));
        assert_eq!(write("b", b"x\ny"), Some((2, 0)), "a last line without a newline counts");
        assert_eq!(write("c", b""), Some((0, 0)));
        assert_eq!(write("d", b"\x89PNG\0\0"), None, "binary");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
