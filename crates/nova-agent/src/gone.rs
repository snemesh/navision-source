// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's folder that went (#1010): Claude Desktop removes its git
//! worktree when it archives its session, a person deletes a folder, and the
//! chat that ran there can neither start its agent nor open its links. The
//! window notices it ([`missing`]) when the chat is shown and before a
//! message goes; the service makes the folder again as a worktree of the
//! repository it came from ([`origin`]) or moves the chat elsewhere
//! ([`crate::wire::Request::Relocate`]).
//!
//! Both read the disk: they run on a thread of their own, never where a
//! window draws or the service's actor works.

use crate::worktree::Tree;
use std::path::{Path, PathBuf};

/// Whether `cwd`, a chat's folder on this computer, is gone. A host's
/// folder (`nova_agent::remote`) is the host's to have: never gone here.
pub fn missing(cwd: &str) -> bool {
    crate::remote::of(cwd).is_none() && !Path::new(cwd).is_dir()
}

/// The repository whose worktree `gone` was, if it can be told: its main
/// folder, to make `gone` again from. Looked for, the surest first:
///
/// 1. a worktree of NovaOS's own layout (`<repo>/.nova/worktrees/<name>`);
/// 2. git's own note of it, left when its folder was deleted by hand: a
///    repository among `projects`' folders whose `.git/worktrees/*/gitdir`
///    names it;
/// 3. a worktree beside it, still there: its `.git` file points at the
///    repository (Claude Desktop keeps a repository's worktrees in one
///    folder, `~/projects/<repo>-<hash>/`);
/// 4. that folder's name: `<repo>-<hash>` beside the repository `<repo>`.
///
/// `None`: none of them, or the repository found went too.
pub fn origin(gone: &Path, projects: &Path) -> Option<PathBuf> {
    let own = Tree::of(gone).map(|t| t.repo);
    let found = own.clone().or_else(|| noted(gone, projects)).or_else(|| beside(gone)).or_else(|| by_name(gone))?;
    // A folder inside a repository's own checkout is no worktree of it.
    let inside = own.is_none() && gone.starts_with(&found);
    (is_repo(&found) && !inside).then_some(found)
}

/// A repository's main folder: its `.git` is a folder, not a worktree's link.
fn is_repo(dir: &Path) -> bool {
    dir.join(".git").is_dir()
}

/// The repositories in `projects` whose git still notes a worktree at `gone`.
fn noted(gone: &Path, projects: &Path) -> Option<PathBuf> {
    let want = gone.join(".git");
    let repos = std::fs::read_dir(projects).ok()?;
    repos.flatten().map(|e| e.path()).filter(|r| is_repo(r)).find(|repo| {
        let Ok(trees) = std::fs::read_dir(repo.join(".git").join("worktrees")) else { return false };
        trees.flatten().any(|t| std::fs::read_to_string(t.path().join("gitdir")).is_ok_and(|g| Path::new(g.trim()) == want))
    })
}

/// The repository of a worktree that is still beside `gone`, in its
/// nearest folder that is there.
fn beside(gone: &Path) -> Option<PathBuf> {
    let dir = gone.ancestors().skip(1).find(|a| a.is_dir())?;
    let entries = std::fs::read_dir(dir).ok()?;
    entries.flatten().map(|e| e.path()).filter(|p| p.as_path() != gone).find_map(|p| linked(&p.join(".git")))
}

/// The main folder of the repository a worktree's `.git` file links to:
/// `gitdir: <repo>/.git/worktrees/<name>`.
fn linked(dot_git: &Path) -> Option<PathBuf> {
    if !dot_git.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(dot_git).ok()?;
    let dir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let common = dir.parent().filter(|w| w.file_name().is_some_and(|n| n == "worktrees"))?.parent()?;
    let main = common.parent().filter(|_| common.file_name().is_some_and(|n| n == ".git"))?;
    Some(main.to_path_buf())
}

/// `<repo>` beside a folder of `gone`'s path called `<repo>-<hash>`.
fn by_name(gone: &Path) -> Option<PathBuf> {
    gone.ancestors().skip(1).find_map(|a| {
        let name = a.file_name()?.to_str()?;
        let (stem, hash) = name.rsplit_once('-')?;
        let hashed = hash.len() >= 6 && hash.chars().all(|c| c.is_ascii_hexdigit());
        let repo = a.parent()?.join(stem);
        (hashed && !stem.is_empty() && is_repo(&repo)).then_some(repo)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-agent-gone-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn repo(at: &Path) {
        std::fs::create_dir_all(at.join(".git/worktrees")).unwrap();
    }

    #[test]
    fn a_folder_that_is_there_or_a_hosts_is_not_gone() {
        let dir = scratch("missing");
        assert!(!missing(dir.to_str().unwrap()));
        assert!(missing(dir.join("went").to_str().unwrap()));
        assert!(!missing("ssh://bs/~/projects/NovaOS"), "the host's to have");
    }

    #[test]
    fn a_worktree_of_our_own_layout_names_its_repository() {
        let dir = scratch("own");
        repo(&dir.join("web"));
        let gone = dir.join("web/.nova/worktrees/s12");
        assert_eq!(origin(&gone, &dir), Some(dir.join("web")));
        std::fs::remove_dir_all(dir.join("web")).unwrap();
        assert_eq!(origin(&gone, &dir), None, "the repository went too");
    }

    #[test]
    fn gits_note_of_a_folder_deleted_by_hand_names_it() {
        let dir = scratch("noted");
        let projects = dir.join("projects");
        repo(&projects.join("shop"));
        repo(&projects.join("other"));
        let gone = dir.join("trees/feature");
        std::fs::create_dir_all(projects.join("shop/.git/worktrees/feature")).unwrap();
        std::fs::write(projects.join("shop/.git/worktrees/feature/gitdir"), format!("{}\n", gone.join(".git").display())).unwrap();
        assert_eq!(origin(&gone, &projects), Some(projects.join("shop")));
    }

    #[test]
    fn a_worktree_left_beside_it_or_the_folders_name_names_it() {
        let dir = scratch("beside");
        let projects = dir.join("projects");
        repo(&projects.join("NovaOS"));
        let trees = projects.join("NovaOS-382a17e7dbb51f39");
        let gone = trees.join("visual-smoothness-macos-21a2d1");
        // Claude Desktop removed its worktree, the folder of them is left.
        std::fs::create_dir_all(&trees).unwrap();
        assert_eq!(origin(&gone, &projects), Some(projects.join("NovaOS")), "by the folder's name");
        std::fs::remove_dir_all(&trees).unwrap();
        assert_eq!(origin(&gone, &projects), Some(projects.join("NovaOS")), "the folder of them went too: still by its name");
        // A worktree still there, of a repository by another name.
        repo(&projects.join("site"));
        let mates = projects.join("wt");
        std::fs::create_dir_all(mates.join("left")).unwrap();
        std::fs::write(mates.join("left/.git"), format!("gitdir: {}\n", projects.join("site/.git/worktrees/left").display())).unwrap();
        assert_eq!(origin(&mates.join("went"), &projects), Some(projects.join("site")));
    }

    #[test]
    fn a_plain_folder_has_no_repository_to_come_from() {
        let dir = scratch("plain");
        let projects = dir.join("projects");
        repo(&projects.join("NovaOS"));
        assert_eq!(origin(&dir.join("notes/old"), &projects), None);
        assert_eq!(origin(&projects.join("NovaOS-notes/x"), &projects), None, "«notes» is no hash");
        assert_eq!(origin(&projects.join("NovaOS/docs/old"), &projects), None, "a folder of the checkout is no worktree");
    }
}
