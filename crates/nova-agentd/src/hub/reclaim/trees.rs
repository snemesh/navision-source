// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Two sources in the checkouts of a repository: the worktrees of closed
//! sessions and tasks that hold no work ([`Worktrees`]), and Cargo's
//! `target/` in the worktrees that stay ([`Targets`]).
//!
//! - **A worktree goes** when it is ours (`.nova/worktrees/sNNN`, made by
//!   the service) and holds nothing a removal would lose: no changed file,
//!   still on its branch, and every commit past its start on the server or
//!   in the main checkout's HEAD. Anything else stays, with why — the same
//!   look as the archive's ([`git::held`]).
//! - **A `target/` goes** in any worktree of the repository but the main
//!   folder — a Claude Code one too — when Cargo made it (`CACHEDIR.TAG`)
//!   and git ignores it: it is built again, and no work is in it, so a
//!   worktree with work keeps its files and loses only its build.

use super::git::{self, Branch, Held};
use super::source::{How, Look, Scope, Source};
use crate::hub::worktree::Lease;
use crate::words::reclaim as w;
use nova_agent::{reclaim::Kind, worktree::{Tree, DIR}};
use std::path::{Path, PathBuf};

/// The worktrees of closed sessions and tasks.
pub struct Worktrees;

impl Source for Worktrees {
    fn kind(&self) -> Kind {
        Kind::Worktree
    }

    fn find(&self, scope: &Scope, look: &mut Look) {
        for repo in &scope.repos {
            let Ok(names) = std::fs::read_dir(repo.join(DIR)) else { continue };
            let head = main_head(repo);
            let mut names: Vec<String> = names.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            for name in names {
                let tree = Tree::new(repo, &name);
                let branch = Some(tree.branch());
                if let Some(why) = scope.holds(&tree.path) {
                    look.leave(tree.path, branch, why);
                    continue;
                }
                if !git::ours(&tree) {
                    look.leave(tree.path, branch, w::not_ours().into());
                    continue;
                }
                match verdict(&tree, head.as_deref()) {
                    Ok((why, how)) => look.offer(tree.path, branch, why, How::Worktree(how)),
                    Err(why) => look.leave(tree.path, branch, why),
                }
            }
        }
    }

    fn remove(&self, found: &super::source::Found, lease: &Lease) -> Result<(), String> {
        let How::Worktree(_) = found.how else { return Err(w::not_this_kind().into()) };
        let tree = Tree::of(&found.path).filter(|t| t.path == found.path).ok_or_else(|| crate::words::tree::not_ours(&found.path.display().to_string()))?;
        // Looked at again under the lease: what the list said may be old.
        let (_, branch) = verdict(&tree, main_head(&tree.repo).as_deref())?;
        git::remove(lease, &tree, branch)
    }
}

/// Why `tree` may go and how its branch goes, else why it stays.
pub(super) fn verdict(tree: &Tree, head: Option<&str>) -> Result<(String, Branch), String> {
    match git::held(tree) {
        Held::Nothing => Ok((w::empty_tree().into(), Branch::IfAtStart)),
        held @ Held::Commits(n) => {
            let Some(head) = head else { return Err(held.why(tree).unwrap_or_default()) };
            match git::only_here(&tree.path, "HEAD", Some(head)) {
                Ok(0) => Ok((w::all_kept_elsewhere(n), Branch::Keep)),
                Ok(lost) => Err(w::only_here(lost)),
                Err(err) => Err(crate::words::tree::commits_uncounted(&err)),
            }
        }
        held => Err(held.why(tree).unwrap_or_default()),
    }
}

/// The commit the main checkout of `repo` is on.
pub(super) fn main_head(repo: &Path) -> Option<String> {
    git::git(repo, ["rev-parse", "--verify", "HEAD^{commit}"]).ok().map(|s| s.trim().to_string())
}

/// The Cargo builds of the worktrees that stay.
pub struct Targets;

/// What Cargo puts at the top of a `target/` it made.
const CARGO_TAG: &str = "CACHEDIR.TAG";

impl Source for Targets {
    fn kind(&self) -> Kind {
        Kind::Target
    }

    fn find(&self, scope: &Scope, look: &mut Look) {
        for repo in &scope.repos {
            for tree in checkouts(repo).into_iter().filter(|t| t != repo) {
                let target = tree.join("target");
                if !target.join(CARGO_TAG).is_file() {
                    continue;
                }
                // Whoever works in the checkout may be building there.
                if let Some(why) = scope.holds(&tree).or_else(|| scope.holds(&target)) {
                    look.leave(target, None, why);
                    continue;
                }
                // Ignored, and nothing of it tracked: no work is in it.
                let ignored = git::git(&tree, ["check-ignore", "-q", "target"]).is_ok();
                let tracked = git::git(&tree, ["ls-files", "--", "target"]).map_or(true, |s| !s.trim().is_empty());
                if !ignored || tracked {
                    look.leave(target, None, w::target_in_git().into());
                    continue;
                }
                look.offer(target, None, w::cargo_build().into(), How::Folder);
            }
        }
    }

    /// The checkout the build is of: whoever works there may be building.
    fn guards(&self, found: &super::source::Found) -> PathBuf {
        found.path.parent().map_or_else(|| found.path.clone(), Path::to_path_buf)
    }

    fn remove(&self, found: &super::source::Found, lease: &Lease) -> Result<(), String> {
        lease.covers(&found.path)?;
        std::fs::remove_dir_all(&found.path).map_err(|e| crate::words::tree::not_removed(&e.to_string()))
    }
}

/// Every checkout of `repo` git knows of whose folder is there: the main
/// one first, then its worktrees.
fn checkouts(repo: &Path) -> Vec<PathBuf> {
    let Ok(list) = git::git(repo, ["worktree", "list", "--porcelain"]) else { return Vec::new() };
    list.lines().filter_map(|l| l.strip_prefix("worktree ")).map(PathBuf::from).filter(|p| p.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::super::git::tests::{commit, repo_at};
    use super::*;
    use nova_agent::wire::Base;
    use nova_words::lang::{with, Lang};

    fn look(source: &dyn Source, scope: &Scope) -> Look {
        let mut look = Look::default();
        with(Lang::Ru, || source.find(scope, &mut look));
        look
    }

    fn cargo_target(tree: &Path) {
        std::fs::create_dir_all(tree.join("target/debug")).unwrap();
        std::fs::write(tree.join("target").join(CARGO_TAG), "Signature: 8a477f597d28d172789f06886806bc55\n").unwrap();
        std::fs::write(tree.join("target/debug/big"), vec![0u8; 4096]).unwrap();
    }

    #[test]
    fn an_empty_or_merged_worktree_goes_and_work_stays() {
        let dir = repo_at("reclaim-trees");
        let r = git::repo(&dir).unwrap().unwrap();
        let empty = git::make(&dir, &r, "s1", Base::Head).unwrap();
        let changed = git::make(&dir, &r, "s2", Base::Head).unwrap();
        std::fs::write(changed.path.join("a.txt"), "changed\n").unwrap();
        let committed = git::make(&dir, &r, "s3", Base::Head).unwrap();
        commit(&committed.path, "b.txt");
        let merged = git::make(&dir, &r, "s4", Base::Head).unwrap();
        commit(&merged.path, "c.txt");
        git::git(&dir, ["merge", "-q", "--ff-only", "nova/s4"]).unwrap();
        let open = git::make(&dir, &r, "s5", Base::Head).unwrap();
        let scope = Scope { repos: vec![r.main.clone()], busy: vec![open.path.clone()], ..Default::default() };
        let got = look(&Worktrees, &scope);
        let found: Vec<_> = got.found.iter().map(|f| (f.path.file_name().unwrap().to_string_lossy().into_owned(), f.how.clone())).collect();
        assert_eq!(found, [("s1".to_string(), How::Worktree(Branch::IfAtStart)), ("s4".to_string(), How::Worktree(Branch::Keep))]);
        let left: Vec<_> = got.left.iter().map(|l| (l.path.file_name().unwrap().to_string_lossy().into_owned(), l.why.clone())).collect();
        assert_eq!(left[0], ("s2".to_string(), "1 файл с изменениями".to_string()));
        assert_eq!(left[1], ("s3".to_string(), "1 коммит есть только здесь".to_string()));
        assert!(left[2].0 == "s5" && left[2].1.contains("чат"), "{left:?}");
        for f in &got.found {
            Worktrees.remove(f, &Lease::for_test(&Worktrees.guards(f))).unwrap();
        }
        assert!(!empty.path.exists() && !merged.path.exists() && changed.path.exists());
        assert!(git::git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s1"]).is_err(), "an empty one's branch goes with it");
        assert!(git::git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s4"]).is_ok(), "a merged one's stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cargo_build_goes_from_any_worktree_but_the_main_folder() {
        let dir = repo_at("reclaim-targets");
        let r = git::repo(&dir).unwrap().unwrap();
        let ours = git::make(&dir, &r, "s1", Base::Head).unwrap();
        std::fs::write(ours.path.join("a.txt"), "work in progress\n").unwrap();
        let theirs = dir.with_extension("claude-wt");
        let _ = std::fs::remove_dir_all(&theirs);
        git::git(&dir, ["worktree", "add", "-q", "-b", "claude/x", &theirs.to_string_lossy()]).unwrap();
        let plain = git::make(&dir, &r, "s2", Base::Head).unwrap();
        std::fs::create_dir_all(plain.path.join("target")).unwrap();
        for tree in [&dir, &ours.path, &theirs] {
            cargo_target(tree);
        }
        let building = git::make(&dir, &r, "s3", Base::Head).unwrap();
        cargo_target(&building.path);
        let cargo = (building.path.clone(), "cargo".to_string(), 7);
        let scope = Scope { repos: vec![r.main.clone()], programs: vec![cargo], ..Default::default() };
        let got = look(&Targets, &scope);
        assert_eq!(got.left.iter().map(|l| (l.path.clone(), l.why.clone())).collect::<Vec<_>>(), [(building.path.join("target"), "в ней работает программа cargo (pid 7)".to_string())]);
        let mut found: Vec<_> = got.found.iter().map(|f| f.path.clone()).collect();
        found.sort();
        let mut want = vec![ours.path.join("target"), theirs.canonicalize().unwrap().join("target")];
        want.sort();
        assert_eq!(found, want, "not the main folder's, nor a target Cargo did not make");
        assert!(Targets.size(&got.found[0]) >= 4096);
        assert!(Targets.remove(&got.found[0], &Lease::for_test(&ours.path.join("src"))).is_err(), "not without a lease on it");
        Targets.remove(&got.found[0], &Lease::for_test(&Targets.guards(&got.found[0]))).unwrap();
        assert!(!got.found[0].path.exists());
        assert_eq!(std::fs::read_to_string(ours.path.join("a.txt")).unwrap(), "work in progress\n", "the work stays");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&theirs).unwrap();
    }
}
