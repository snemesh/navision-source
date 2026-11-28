// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's worktree on disk, by `git` itself: made, looked into for
//! work, removed ([`nova_agent::worktree`] is the layout). Everything here
//! blocks on git and the disk and runs on a thread of its own, never on
//! the actor.
//!
//! No timeout: these are local git commands (`worktree add` of a big
//! repository checks out every file and takes seconds); git is waited for
//! as long as it runs, and it never waits for a person — the one fetch is
//! [`super::start`]'s, and `GIT_TERMINAL_PROMPT=0` keeps git from asking.

use super::start::Start;
use nova_agent::{
    wire::Base,
    worktree::{Tree, EXCLUDE, LOCK_REASON, MARKER},
};
use std::{
    ffi::OsStr,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Run git in `dir` with `args`: its output, or its words why not.
pub(in crate::hub) fn git<I, S>(dir: &Path, args: I) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    git_with(dir, args, None)
}

/// [`git`] with `input` on its standard input.
fn git_with<I, S>(dir: &Path, args: I, input: Option<&[u8]>) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    // No prompts; no index.lock where only looking (an agent may be committing).
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| crate::words::tree::git_did_not_start(&e))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // Written whole before reading: the lists given are paths a person
        // keeps out of git (`.env`), and git reads its input before it answers.
        let _ = stdin.write_all(input);
    }
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().find(|l| !l.trim().is_empty()).unwrap_or(crate::words::tree::git_failed()).trim().to_string())
    }
}

/// The repository `cwd` is in: its main folder (the one whose `.git` is
/// the common git folder, also when `cwd` is in another worktree), the
/// toplevel of `cwd`'s own checkout, and its git common folder. `None`:
/// not in git (or a bare repository).
pub struct Repo {
    pub main: PathBuf,
    pub top: PathBuf,
    pub common: PathBuf,
}

pub fn repo(cwd: &Path) -> Result<Option<Repo>, String> {
    let out = match git(cwd, ["rev-parse", "--is-bare-repository", "--show-toplevel", "--git-common-dir"]) {
        Ok(out) => out,
        Err(e) if e.contains("not a git repository") => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut lines = out.lines();
    let (Some(bare), Some(top), Some(common)) = (lines.next(), lines.next(), lines.next()) else { return Ok(None) };
    if bare == "true" {
        return Ok(None);
    }
    let top = PathBuf::from(top);
    let common = if Path::new(common).is_absolute() { PathBuf::from(common) } else { cwd.join(common) };
    let common = common.canonicalize().unwrap_or(common);
    // The common folder is `<main>/.git` but for odd layouts (a separate
    // git folder): then the worktrees go in this checkout.
    let main = match common.file_name() {
        Some(n) if n == ".git" => common.parent().map(Path::to_path_buf).unwrap_or_else(|| top.clone()),
        _ => top.clone(),
    };
    Ok(Some(Repo { main, top, common }))
}

/// [`made`] without where it started: the tests' way to make one.
#[cfg(test)]
pub fn make(cwd: &Path, repo: &Repo, wanted: &str, base: Base) -> Result<Tree, String> {
    made(cwd, repo, wanted, base).map(|(tree, _)| tree)
}

/// Make worktree `wanted` (or `wanted-2`, … when that name is taken by a
/// folder or a branch) of `repo` from `base` ([`super::start`]), locked,
/// its start written down, the gitignored files `.worktreeinclude` names
/// copied in; and where it started.
pub fn made(cwd: &Path, repo: &Repo, wanted: &str, base: Base) -> Result<(Tree, Start), String> {
    let start = super::start::start(cwd, repo, base)?;
    exclude(&repo.common)?;
    let tree = free(repo, wanted);
    if let Some(parent) = tree.path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| crate::words::tree::cannot_create(&parent.display(), &e))?;
    }
    let path = tree.path.to_string_lossy().into_owned();
    git(&repo.main, ["worktree", "add", "--lock", "--reason", LOCK_REASON, "-b", &tree.branch(), &path, &start.commit])?;
    marked(repo, &tree, &start)?;
    Ok((tree, start))
}

/// A worktree just added: its start written down (the commit, and what
/// its agent is told of it), its includes copied.
fn marked(repo: &Repo, tree: &Tree, start: &Start) -> Result<(), String> {
    let gitdir = git(&tree.path, ["rev-parse", "--absolute-git-dir"])?;
    let gitdir = Path::new(gitdir.trim());
    std::fs::write(gitdir.join(MARKER), format!("{}\n", start.commit)).map_err(|e| crate::words::tree::cannot_mark(&e))?;
    super::start::write_story(gitdir, start).map_err(|e| crate::words::tree::cannot_mark(&e))?;
    let copied = include(&repo.top, &tree.path);
    tracing::info!(path = %tree.path.display(), branch = %tree.branch(), start = %start.shown(), stale = ?start.stale, copied, "worktree made");
    Ok(())
}

/// How the worktree of a chat reopened from the archive is there again ([`restore`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restored {
    /// Its folder is there: nothing was done.
    There,
    /// Made again from its branch, which the archive left (its commits were pushed).
    FromBranch,
    /// Made again on a new branch of its name, from where a new worktree
    /// starts ([`super::start`]): it went with its branch, holding nothing.
    Fresh(Start),
}

/// Make `tree` again where it was, for a chat reopened from the archive
/// that removed it: the chat's folder and its CLI session (Claude keeps a
/// session by its folder) go on as they were.
pub fn restore(tree: &Tree) -> Result<Restored, String> {
    if tree.path.exists() {
        return Ok(Restored::There);
    }
    let repo = repo(&tree.repo)?.ok_or_else(|| crate::words::tree::not_in_git().to_string())?;
    let (branch, path) = (tree.branch(), tree.path.to_string_lossy().into_owned());
    // A folder deleted by hand leaves git's note of it, locked: it goes first.
    let _ = git(&repo.main, ["worktree", "unlock", &path]);
    git(&repo.main, ["worktree", "prune"])?;
    exclude(&repo.common)?;
    if let Some(parent) = tree.path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| crate::words::tree::cannot_create(&parent.display(), &e))?;
    }
    let add = ["worktree", "add", "--lock", "--reason", LOCK_REASON];
    let (start, how) = if git(&repo.main, ["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
        // Its start: where it left the repository's line; its commits past it are its work again.
        let start = git(&repo.main, ["merge-base", &branch, "HEAD"]).or_else(|_| git(&repo.main, ["rev-parse", "--verify", &format!("{branch}^{{commit}}")]))?;
        git(&repo.main, add.iter().copied().chain([path.as_str(), branch.as_str()]))?;
        (start, Restored::FromBranch)
    } else if let Some(remote) = remote_branch(&repo, &branch) {
        // The archive dropped the branch, its work being on the remote: it starts from there.
        let start = git(&repo.main, ["merge-base", &remote, "HEAD"]).or_else(|_| git(&repo.main, ["rev-parse", "--verify", &format!("{remote}^{{commit}}")]))?;
        git(&repo.main, add.iter().copied().chain(["-b", branch.as_str(), path.as_str(), remote.as_str()]))?;
        (start, Restored::FromBranch)
    } else {
        // Nothing of its own: a new start, as a new worktree's ([`super::start`]).
        let start = super::start::start(&repo.main, &repo, Base::Head)?;
        git(&repo.main, add.iter().copied().chain(["-b", branch.as_str(), path.as_str(), start.commit.as_str()]))?;
        marked(&repo, tree, &start)?;
        return Ok(Restored::Fresh(start));
    };
    marked(&repo, tree, &Start { commit: start.trim().to_string(), from: branch.clone(), stale: None })?;
    Ok(how)
}

/// A remote-tracking branch called `branch`, the first there is.
fn remote_branch(repo: &Repo, branch: &str) -> Option<String> {
    let found = git(&repo.main, ["for-each-ref", "--format=%(refname)", &format!("refs/remotes/*/{branch}")]).ok()?;
    found.lines().map(str::trim).find(|r| !r.is_empty()).map(str::to_string)
}

/// The first name from `wanted` whose folder and branch are both free.
fn free(repo: &Repo, wanted: &str) -> Tree {
    (1..)
        .map(|n| if n == 1 { wanted.to_string() } else { format!("{wanted}-{n}") })
        .map(|name| Tree::new(&repo.main, &name))
        .find(|t| !t.path.exists() && git(&repo.main, ["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", t.branch())]).is_err())
        .expect("names never run out")
}

/// `.nova/` in the repository's own `info/exclude`, once: the worktrees are
/// no untracked files of the main checkout, and nothing to commit.
fn exclude(common: &Path) -> Result<(), String> {
    let info = common.join("info");
    let file = info.join("exclude");
    let now = std::fs::read_to_string(&file).unwrap_or_default();
    if now.lines().any(|l| l.trim() == EXCLUDE) {
        return Ok(());
    }
    std::fs::create_dir_all(&info).map_err(|e| crate::words::tree::cannot_create(&info.display(), &e))?;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&file).map_err(|e| crate::words::tree::cannot_open(&file.display(), &e))?;
    let lead = if now.is_empty() || now.ends_with('\n') { "" } else { "\n" };
    // One write of a few bytes in append mode: another writer's line is
    // not cut by it.
    f.write_all(format!("{lead}# worktrees of Помощник sessions (nova-agentd)\n{EXCLUDE}\n").as_bytes()).map_err(|e| crate::words::tree::cannot_append(&file.display(), &e))
}

/// Copy into `to` the files of `top` that `.worktreeinclude` names and git
/// ignores (Claude Code's file, the same rules: `.gitignore` syntax, and
/// only ignored files, so nothing tracked is copied twice). Returns how
/// many; a file that does not copy is logged and left.
fn include(top: &Path, to: &Path) -> usize {
    let list = top.join(".worktreeinclude");
    if !list.is_file() {
        return 0;
    }
    let list = list.to_string_lossy().into_owned();
    let named = match git(top, ["ls-files", "-z", "--others", "--ignored", &format!("--exclude-from={list}")]) {
        Ok(out) => out,
        Err(err) => {
            tracing::warn!(%err, "worktree: cannot read .worktreeinclude");
            return 0;
        }
    };
    if named.is_empty() {
        return 0;
    }
    // Of those, the ones git ignores: `check-ignore` prints them back.
    let ignored = git_with(top, ["check-ignore", "-z", "--stdin"], Some(named.as_bytes())).unwrap_or_default();
    let mut n = 0;
    for rel in ignored.split('\0').filter(|p| !p.is_empty()) {
        let (from, dest) = (top.join(rel), to.join(rel));
        let done = dest.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| copy(&from, &dest));
        match done {
            Ok(()) => n += 1,
            Err(err) => tracing::warn!(%err, file = rel, "worktree: an included file was not copied"),
        }
    }
    n
}

/// A file as it is: a link stays a link, a file keeps its mode.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
    } else {
        std::fs::copy(from, to).map(drop)
    }
}

/// What a worktree holds that removing it would lose.
#[derive(Debug, PartialEq, Eq)]
pub enum Held {
    /// Nothing: no changed or untracked file, no commit past its start,
    /// still on its own branch.
    Nothing,
    /// `n` commits past its start on its own branch, and nothing else.
    Commits(usize),
    /// Anything else, in words: changed files, another branch, a state
    /// that cannot be read (a reason to keep it).
    Other(String),
}

impl Held {
    /// Why it is kept, in words; `None` when it holds nothing.
    pub fn why(&self, tree: &Tree) -> Option<String> {
        match self {
            Held::Nothing => None,
            Held::Commits(n) => Some(crate::words::tree::commits_on(*n, &tree.branch())),
            Held::Other(why) => Some(why.clone()),
        }
    }
}

/// What `tree` holds ([`Held`]).
pub fn held(tree: &Tree) -> Held {
    let status = match git(&tree.path, ["status", "--porcelain=v1", "-z", "--untracked-files=all"]) {
        Ok(s) => s,
        Err(err) => return Held::Other(crate::words::tree::changes_unchecked(&err)),
    };
    let changed = status.split('\0').filter(|e| e.len() > 3).count();
    if changed > 0 {
        return Held::Other(crate::words::tree::changed_files(changed));
    }
    match git(&tree.path, ["symbolic-ref", "-q", "HEAD"]) {
        Ok(head) if head.trim() == format!("refs/heads/{}", tree.branch()) => {}
        _ => return Held::Other(crate::words::tree::other_branch().into()),
    }
    let Some(start) = start(tree) else { return Held::Other(crate::words::tree::start_unknown().into()) };
    match git(&tree.path, ["rev-list", "--count", &format!("{start}..HEAD")]).map(|n| n.trim().parse::<usize>().unwrap_or(1)) {
        Ok(0) => Held::Nothing,
        Ok(n) => Held::Commits(n),
        Err(err) => Held::Other(crate::words::tree::commits_uncounted(&err)),
    }
}

/// How many commits of `tree`'s HEAD no remote-tracking branch has: what
/// a push has not taken anywhere, as this repository last heard of its
/// remotes (nothing is fetched). With no remote every commit counts.
pub fn unpushed(tree: &Tree) -> Result<usize, String> {
    // Only what the worktree added: the commits it started from are the repository's.
    let range = start(tree).map_or_else(|| "HEAD".to_string(), |s| format!("{s}..HEAD"));
    let n = git(&tree.path, ["rev-list", "--count", &range, "--not", "--remotes"])?;
    n.trim().parse().map_err(|_| crate::words::tree::commits_uncounted(&n.trim()))
}

/// How many commits of `rev` (in `dir`'s repository) neither a
/// remote-tracking branch nor `also` has: what removing it would lose
/// when `also` is the main checkout's HEAD (a task merged locally, never
/// pushed, is not lost). Without `also` (the main checkout is on a branch
/// with no commit yet) only the remotes count. Nothing is fetched.
pub fn only_here(dir: &Path, rev: &str, also: Option<&str>) -> Result<usize, String> {
    let n = git(dir, ["rev-list", "--count", rev, "--not", "--remotes"].into_iter().chain(also))?;
    n.trim().parse().map_err(|_| crate::words::tree::commits_uncounted(&n.trim()))
}

/// Whether `tree`'s branch can go with its worktree without losing its
/// work: a remote-tracking branch of its name has every commit, or the
/// repository's own HEAD does. Either way a reopened chat is made again
/// from there ([`restore`]). Nothing is fetched.
pub fn branch_is_safe(tree: &Tree) -> bool {
    let branch = tree.branch();
    let same_name = git(&tree.repo, ["for-each-ref", "--format=%(refname)", &format!("refs/remotes/*/{branch}")]).unwrap_or_default();
    let mine = format!("refs/heads/{branch}");
    let on_remote = same_name.lines().filter(|r| !r.is_empty()).any(|r| git(&tree.repo, ["merge-base", "--is-ancestor", &mine, r]).is_ok());
    on_remote || git(&tree.repo, ["merge-base", "--is-ancestor", &format!("refs/heads/{branch}"), "HEAD"]).is_ok()
}

/// The commit `tree` started from, as [`made`] wrote it.
pub(in crate::hub) fn start(tree: &Tree) -> Option<String> {
    let gitdir = git(&tree.path, ["rev-parse", "--absolute-git-dir"]).ok()?;
    let s = std::fs::read_to_string(Path::new(gitdir.trim()).join(MARKER)).ok()?;
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Whether `tree` is one we made: git knows it as a worktree and it has
/// our start written down.
pub fn ours(tree: &Tree) -> bool {
    tree.path.is_dir() && start(tree).is_some()
}

/// What goes with a worktree's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    /// It held no work ([`held`]): its branch goes only if it is still
    /// where it started (a compare-and-delete: a commit made meanwhile
    /// keeps it).
    IfAtStart,
    /// Its commits are pushed: the branch stays, the folder goes.
    Keep,
    /// The user chose to drop the work: the branch goes too, as Claude
    /// Code's «remove».
    Delete,
}

/// Remove `tree`, and its branch as `branch` says.
pub fn remove(lease: &super::Lease, tree: &Tree, branch: Branch) -> Result<(), String> {
    lease.covers(&tree.path)?;
    let start = start(tree);
    let path = tree.path.to_string_lossy().into_owned();
    let _ = git(&tree.repo, ["worktree", "unlock", &path]);
    git(&tree.repo, ["worktree", "remove", "--force", &path])?;
    let name = format!("refs/heads/{}", tree.branch());
    let dropped = match (branch, start) {
        (Branch::IfAtStart, Some(start)) => git(&tree.repo, ["update-ref", "-d", &name, &start]),
        (Branch::IfAtStart, None) | (Branch::Keep, _) => Ok(String::new()),
        (Branch::Delete, _) => git(&tree.repo, ["branch", "-D", &tree.branch()]),
    };
    if let Err(err) = dropped {
        tracing::info!(%err, branch = name, "worktree removed, its branch kept");
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A repository with one commit in a folder of its own.
    pub fn repo_at(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-wt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(args).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap().status.success(), "{args:?}");
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        std::fs::write(dir.join(".gitignore"), ".env\ntarget/\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "one"]);
        dir
    }

    pub fn commit(dir: &Path, file: &str) {
        std::fs::write(dir.join(file), "x\n").unwrap();
        let g = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(dir).args(args).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap().status.success(), "{args:?}");
        g(&["add", file]);
        g(&["commit", "-q", "-m", file]);
    }

    /// Run with the tests' folders inside a repository (`NOVA_TEST_RUNNER_TOP=<a checkout>/.tmp`):
    /// without scripts/test-runner's GIT_CEILING_DIRECTORIES git finds that checkout above
    /// a folder that is no repository, and the tests' worktrees (`nova/s2`…) go there.
    #[test]
    fn a_folder_of_the_tests_that_is_no_repository_is_none_wherever_the_temp_folder_is() {
        let dir = std::env::temp_dir().join(format!("nova-wt-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let found = repo(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found.unwrap().is_none());
    }

    #[test]
    fn a_worktree_is_made_locked_excluded_with_its_includes_and_a_clean_one_goes_whole() {
        let dir = repo_at("make");
        std::fs::write(dir.join(".env"), "KEY=1\n").unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::write(dir.join("target/debug/big"), "build").unwrap();
        std::fs::write(dir.join(".worktreeinclude"), ".env\na.txt\n").unwrap();
        let r = repo(&dir).unwrap().unwrap();
        assert_eq!(r.main, dir.canonicalize().unwrap());
        let t = make(&dir, &r, "s7", Base::Head).unwrap();
        assert_eq!((t.name.as_str(), t.branch()), ("s7", "nova/s7".to_string()));
        assert_eq!(std::fs::read_to_string(t.path.join(".env")).unwrap(), "KEY=1\n", "an ignored file it names is copied");
        assert!(!t.path.join("target").exists(), "an ignored file it does not name is not");
        assert!(std::fs::read_to_string(dir.join(".git/info/exclude")).unwrap().contains(EXCLUDE));
        assert_eq!(git(&dir, ["status", "--porcelain"]).unwrap(), "?? .worktreeinclude\n", "the worktrees are no untracked files");
        assert!(git(&dir, ["worktree", "list", "--porcelain"]).unwrap().contains(&format!("locked {LOCK_REASON}")));
        assert!(ours(&t));
        // The name is taken now: the next one gets another.
        let t2 = make(&dir, &r, "s7", Base::Head).unwrap();
        assert_eq!(t2.name, "s7-2");
        assert_eq!(held(&t), Held::Nothing, "an included file is ignored: no work");
        remove(&super::super::Lease::for_test(&t.path), &t, Branch::IfAtStart).unwrap();
        assert!(!t.path.exists());
        assert!(git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s7"]).is_err(), "its branch went with it");
        remove(&super::super::Lease::for_test(&t2.path), &t2, Branch::IfAtStart).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn work_is_told_and_a_branch_with_commits_is_never_dropped_as_clean() {
        let dir = repo_at("work");
        let r = repo(&dir).unwrap().unwrap();
        let t = make(&dir, &r, "s1", Base::Head).unwrap();
        std::fs::write(t.path.join("a.txt"), "changed\n").unwrap();
        std::fs::write(t.path.join("new.txt"), "new\n").unwrap();
        assert_eq!(held(&t).why(&t).as_deref(), Some("2 файла с изменениями"));
        std::fs::remove_file(t.path.join("new.txt")).unwrap();
        commit(&t.path, "a.txt");
        assert_eq!(held(&t).why(&t).as_deref(), Some("1 коммит на ветке nova/s1"));
        // Even told «clean» by mistake, the compare-and-delete keeps the branch.
        remove(&super::super::Lease::for_test(&t.path), &t, Branch::IfAtStart).unwrap();
        assert!(git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s1"]).is_ok(), "the branch with a commit stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn commits_count_as_pushed_once_a_remote_tracking_branch_has_them() {
        let dir = repo_at("pushed");
        let r = repo(&dir).unwrap().unwrap();
        let t = make(&dir, &r, "s1", Base::Head).unwrap();
        commit(&t.path, "b.txt");
        assert_eq!(held(&t), Held::Commits(1));
        assert!(unpushed(&t).unwrap() >= 1, "no remote: nothing is pushed");
        // A bare remote: pushing the branch makes its tracking ref.
        let remote = dir.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote);
        assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).status().unwrap().success());
        git(&dir, ["remote", "add", "origin", &remote.to_string_lossy()]).unwrap();
        git(&t.path, ["push", "-q", "origin", "HEAD"]).unwrap();
        assert_eq!(unpushed(&t).unwrap(), 0, "pushed: on origin/nova/s1");
        commit(&t.path, "c.txt");
        assert_eq!(unpushed(&t).unwrap(), 1, "a commit since the push");
        git(&t.path, ["push", "-q", "origin", "HEAD"]).unwrap();
        remove(&super::super::Lease::for_test(&t.path), &t, Branch::Keep).unwrap();
        assert!(!t.path.exists());
        assert!(git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s1"]).is_ok(), "the branch stays");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn outside_git_and_an_empty_repository_are_said_so() {
        let plain = std::env::temp_dir().join(format!("nova-wt-plain-{}", std::process::id()));
        std::fs::create_dir_all(&plain).unwrap();
        assert!(repo(&plain).unwrap().is_none());
        let empty = plain.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(Command::new("git").arg("-C").arg(&empty).args(["init", "-q"]).status().unwrap().success());
        let r = repo(&empty).unwrap().unwrap();
        assert!(make(&empty, &r, "s1", Base::Head).unwrap_err().contains("нет коммитов"));
        std::fs::remove_dir_all(&plain).unwrap();
    }

    #[test]
    fn a_worktree_of_a_worktree_goes_in_the_main_repository_from_its_head() {
        let dir = repo_at("nested");
        let r = repo(&dir).unwrap().unwrap();
        let first = make(&dir, &r, "s1", Base::Head).unwrap();
        commit(&first.path, "b.txt");
        let inner = repo(&first.path).unwrap().unwrap();
        assert_eq!(inner.main, r.main, "the main folder, not the worktree");
        let second = make(&first.path, &inner, "s2", Base::Head).unwrap();
        assert!(second.path.starts_with(&r.main) && second.path.join("b.txt").exists(), "from the worktree's own head");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
