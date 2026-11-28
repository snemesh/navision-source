// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The disk's part of a chat's move (#1010), on a thread of its own: its
//! folder made again from the repository it came from, or the new folder
//! looked at and the CLIs' sessions carried there.
//!
//! No timeout: local git (`worktree add` checks out every file of a big
//! repository and takes seconds) and file copies; nothing fetches, and git
//! never asks (`GIT_TERMINAL_PROMPT=0`, [`git::git`]). The window waits for
//! the reply, as it waits for a worktree being made.

use crate::hub::worktree::{git::{self, Restored}, start};
use nova_agent::{wire::Base, worktree::Tree, Provider};
use std::path::{Path, PathBuf};

/// What the thread is given.
pub struct Job {
    /// The chat's folder now.
    pub old: String,
    /// Where it goes; the same as `old` with `remake`.
    pub cwd: String,
    pub remake: bool,
    /// The CLIs' sessions of the chat: its current one first, then its legs.
    pub sessions: Vec<(Provider, String)>,
    /// The user's home: the CLIs' settings folders and `~/projects` are in it.
    pub home: PathBuf,
}

/// What became of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// The git command that made the folder again, and what it says.
    pub remade: Option<(String, String)>,
    /// The sessions that go on in the new folder.
    pub carried: Vec<String>,
}

pub fn run(job: &Job) -> Result<Done, String> {
    let w = crate::words::relocate::not_a_folder;
    if job.remake {
        let remade = remake(Path::new(&job.old), &job.home.join("projects"))?;
        // The same folder again: every session goes on where it was.
        return Ok(Done { remade, carried: job.sessions.iter().map(|(_, s)| s.clone()).collect() });
    }
    let to = Path::new(&job.cwd);
    if !to.is_dir() {
        return Err(w(&job.cwd));
    }
    let carried = job.sessions.iter().filter(|(p, s)| carries(*p, s, to, &job.home)).map(|(_, s)| s.clone()).collect();
    Ok(Done { remade: None, carried })
}

/// Whether `provider`'s CLI goes on with `session` in `to`.
fn carries(provider: Provider, session: &str, to: &Path, home: &Path) -> bool {
    let Some(adapter) = provider.adapter() else { return false };
    // Its settings folder is the user's: caged agents' link the sessions to it (`cli_dir`).
    let cli = crate::cli_dir::CliDir::of(provider);
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let folder = cli.map_or_else(|| home.to_path_buf(), |c| c.user_folder(home, &data, var(c.var())));
    adapter.carry(session, to, &folder)
}

/// Make `path` again: a worktree of NovaOS's layout from its branch
/// ([`git::restore`]), any other detached at the repository's remote main
/// line. `None`: it is there, nothing was made.
fn remake(path: &Path, projects: &Path) -> Result<Option<(String, String)>, String> {
    if path.is_dir() {
        return Ok(None);
    }
    let shown = path.display();
    let repo = nova_agent::gone::origin(path, projects).ok_or_else(|| crate::words::relocate::no_origin(&shown))?;
    if let Some(tree) = Tree::of(path) {
        let (command, base) = match git::restore(&tree)? {
            Restored::There => return Ok(None),
            Restored::FromBranch => (format!("git worktree add {} {}", shown, tree.branch()), tree.branch()),
            Restored::Fresh(start) => (format!("git worktree add -b {} {} {}", tree.branch(), shown, start.from), start.shown()),
        };
        return Ok(Some((command, crate::words::relocate::remade(&shown, &base))));
    }
    // A note of it, left when its folder was deleted by hand, would refuse the path.
    git::git(&repo, ["worktree", "prune"])?;
    let r = git::repo(&repo)?.ok_or_else(|| crate::words::tree::not_in_git().to_string())?;
    // Where a new worktree starts ([`crate::hub::worktree::start`]): the fresh remote line.
    let start = start::start(&repo, &r, Base::Remote)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| crate::words::tree::cannot_create(&parent.display(), &e))?;
    }
    let at = path.to_string_lossy();
    git::git(&repo, ["worktree", "add", "--detach", &at, &start.commit])?;
    let command = format!("git worktree add --detach {at} {}", start.from);
    Ok(Some((command, crate::words::relocate::remade(&shown, &start.shown()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::worktree::git::tests::repo_at;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-agentd-relocate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_claude_desktop_worktree_that_went_is_made_again_detached() {
        let home = scratch("remake");
        std::fs::create_dir_all(home.join("projects")).unwrap();
        std::fs::rename(repo_at("relocate"), home.join("projects/NovaOS")).unwrap();
        let gone = home.join("projects/NovaOS-382a17e7dbb51f39/visual-21a2d1");
        let job = Job { old: gone.to_string_lossy().into(), cwd: gone.to_string_lossy().into(), remake: true, sessions: vec![(Provider::CLAUDE, "s1".into())], home: home.clone() };
        let done = run(&job).unwrap();
        assert!(gone.join("a.txt").is_file(), "checked out again");
        let (command, said) = done.remade.unwrap();
        assert_eq!(command, format!("git worktree add --detach {} HEAD", gone.display()), "no remote: the repository's HEAD");
        assert!(said.contains("HEAD"), "{said}");
        assert_eq!(done.carried, ["s1"], "the same folder: its conversation goes on");
        assert_eq!(run(&job).unwrap().remade, None, "there now: nothing to make");
    }

    #[test]
    fn a_folder_of_no_repository_is_not_made_up() {
        let home = scratch("no-origin");
        let gone = home.join("notes/old");
        let job = Job { old: gone.to_string_lossy().into(), cwd: gone.to_string_lossy().into(), remake: true, sessions: Vec::new(), home };
        assert!(run(&job).unwrap_err().contains("репозитор") || run(&job).unwrap_err().contains("repository"));
    }

    #[test]
    fn a_move_to_a_folder_that_is_not_there_is_refused() {
        let home = scratch("not-there");
        let job = Job { old: "/gone".into(), cwd: home.join("nope").to_string_lossy().into(), remake: false, sessions: Vec::new(), home: home.clone() };
        assert!(run(&job).is_err());
        let job = Job { cwd: home.to_string_lossy().into(), sessions: vec![(Provider::CODEX, "th1".into()), (Provider::new("goose"), "g1".into())], ..job };
        assert_eq!(run(&job).unwrap().carried, ["th1"], "Codex's thread goes anywhere; an unknown agent starts anew");
    }
}
