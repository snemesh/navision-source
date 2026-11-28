// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One session's worktree and branch, for «Удалить навсегда»
//! (`hub/erase`): the same rules as the whole sweep — [`Scope::holds`],
//! then what git says the worktree holds ([`trees::verdict`]) — and the
//! branch `nova/sNNN` too once no commit of it is only here
//! ([`git::only_here`]). What stays goes to [`Erased::kept`] with why.
//! Under the lease the hub took for it ([`Lease`]), or nothing is removed.
//! Blocks on git and the disk: run on a thread of its own.

use super::source::Scope;
use crate::hub::worktree::{lease::branch_home, Lease};
use super::{git, trees};
use crate::words::reclaim as w;
use nova_agent::{
    erase::Erased,
    reclaim::{Kind, Spared},
    worktree::Tree,
};

/// Remove `tree` and its branch unless they hold work; say so in `out`.
pub(in crate::hub) fn leftovers(tree: &Tree, scope: &Scope, lease: Result<Lease, String>, out: &mut Erased) {
    let branch = tree.branch();
    let mut keep = |kind, path: &std::path::Path, why: String| {
        out.kept.push(Spared { kind, path: path.to_string_lossy().into_owned(), branch: Some(branch.clone()), why });
    };
    if let Some(why) = scope.holds(&tree.path) {
        return keep(Kind::Worktree, &tree.path, why);
    }
    // The folder and the branch alike: one lease on where it was checked out.
    let lease = match lease {
        Ok(lease) => lease,
        Err(why) => return keep(Kind::Worktree, &tree.path, why),
    };
    let head = trees::main_head(&tree.repo);
    if tree.path.exists() {
        if !git::ours(tree) {
            return keep(Kind::Worktree, &tree.path, w::not_ours().into());
        }
        let how = match trees::verdict(tree, head.as_deref()) {
            Ok((_, how)) => how,
            Err(why) => return keep(Kind::Worktree, &tree.path, why),
        };
        let bytes = nova_paths::size::dir_size(&tree.path, usize::MAX, &|| true).unwrap_or(0);
        if let Err(why) = git::remove(&lease, tree, how) {
            return keep(Kind::Worktree, &tree.path, why);
        }
        out.removed.push(tree.path.to_string_lossy().into_owned());
        out.freed += bytes;
    }
    // The folder is gone (now, or by the archive): the branch, if it is left.
    let name = format!("refs/heads/{branch}");
    let Ok(sha) = git::git(&tree.repo, ["rev-parse", "--verify", "--quiet", &name]) else { return };
    let sha = sha.trim();
    if let Err(why) = lease.covers(&branch_home(&tree.repo, &branch)) {
        return keep(Kind::Branch, &tree.repo, why);
    }
    // No commit under the main checkout: nothing there has the branch's commits (never the branch itself).
    match git::only_here(&tree.repo, sha, head.as_deref()) {
        Ok(0) => match git::git(&tree.repo, ["update-ref", "-d", &name, sha]) {
            Ok(_) => out.removed.push(format!("{}#{branch}", tree.repo.display())),
            Err(why) => keep(Kind::Branch, &tree.repo, why),
        },
        Ok(n) => keep(Kind::Branch, &tree.repo, w::only_here(n)),
        Err(err) => keep(Kind::Branch, &tree.repo, crate::words::tree::commits_uncounted(&err)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::git::tests::{commit, repo_at};
    use super::*;
    use nova_agent::wire::Base;
    use nova_words::lang::{with, Lang};

    fn erase(tree: &Tree, scope: &Scope) -> Erased {
        let mut out = Erased::default();
        with(Lang::Ru, || leftovers(tree, scope, Ok(Lease::for_test(&tree.path)), &mut out));
        out
    }

    fn has_branch(dir: &std::path::Path, name: &str) -> bool {
        git::git(dir, ["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).is_ok()
    }

    #[test]
    fn work_found_nowhere_else_stays_and_the_rest_goes_with_its_branch() {
        let dir = repo_at("erase-one");
        let r = git::repo(&dir).unwrap().unwrap();
        let scope = Scope { repos: vec![r.main.clone()], ..Default::default() };

        let empty = git::make(&dir, &r, "s1", Base::Head).unwrap();
        let done = erase(&empty, &scope);
        assert!(done.kept.is_empty(), "{:?}", done.kept);
        assert_eq!(done.removed, [empty.path.to_string_lossy().into_owned()]);
        assert!(!empty.path.exists() && !has_branch(&dir, "nova/s1"));

        let merged = git::make(&dir, &r, "s2", Base::Head).unwrap();
        commit(&merged.path, "m.txt");
        git::git(&dir, ["merge", "-q", "--ff-only", "nova/s2"]).unwrap();
        let done = erase(&merged, &scope);
        assert_eq!(done.removed.len(), 2, "the folder, then its branch: {done:?}");
        assert!(!merged.path.exists() && !has_branch(&dir, "nova/s2"));

        let committed = git::make(&dir, &r, "s3", Base::Head).unwrap();
        commit(&committed.path, "c.txt");
        let done = erase(&committed, &scope);
        assert!(done.removed.is_empty());
        assert_eq!((done.kept[0].kind, done.kept[0].why.as_str()), (Kind::Worktree, "1 коммит есть только здесь"));
        assert!(committed.path.exists() && has_branch(&dir, "nova/s3"));

        let changed = git::make(&dir, &r, "s4", Base::Head).unwrap();
        std::fs::write(changed.path.join("a.txt"), "changed\n").unwrap();
        assert_eq!(erase(&changed, &scope).kept[0].why, "1 файл с изменениями");
        assert!(changed.path.exists());

        let busy = git::make(&dir, &r, "s5", Base::Head).unwrap();
        let held = Scope { busy: vec![busy.path.clone()], ..scope.clone() };
        assert!(erase(&busy, &held).kept[0].why.contains("чат"));

        // The archive removed the folder and kept the branch of a pushed task.
        let left = git::make(&dir, &r, "s6", Base::Head).unwrap();
        commit(&left.path, "l.txt");
        git::remove(&crate::hub::worktree::Lease::for_test(&left.path), &left, git::Branch::Keep).unwrap();
        let done = erase(&left, &scope);
        assert_eq!((done.kept[0].kind, done.kept[0].why.as_str()), (Kind::Branch, "1 коммит есть только здесь"), "not pushed here");
        git::git(&dir, ["merge", "-q", "--ff-only", "nova/s6"]).unwrap();
        assert_eq!(erase(&left, &scope).removed, [format!("{}#nova/s6", dir.display())]);
        assert!(!has_branch(&dir, "nova/s6"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// A branch left by the archive holds a commit found nowhere else, and the main checkout is on a branch
    /// with no commit yet (HEAD names nothing): the branch is not compared with itself, it stays.
    #[test]
    fn a_branch_with_its_own_commits_stays_when_the_main_head_is_unborn() {
        let dir = repo_at("erase-unborn");
        let r = git::repo(&dir).unwrap().unwrap();
        let scope = Scope { repos: vec![r.main.clone()], ..Default::default() };
        let left = git::make(&dir, &r, "s1", Base::Head).unwrap();
        commit(&left.path, "only-here.txt");
        git::remove(&Lease::for_test(&left.path), &left, git::Branch::Keep).unwrap();
        git::git(&dir, ["switch", "-q", "--orphan", "fresh"]).unwrap();
        let done = erase(&left, &scope);
        assert!(has_branch(&dir, "nova/s1"), "removed {:?}", done.removed);
        // Counted against the remotes alone: its own commit and the one it started from.
        assert_eq!(done.kept.iter().map(|k| (k.kind, k.why.as_str())).collect::<Vec<_>>(), [(Kind::Branch, "2 коммита есть только здесь")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
