// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The branches `nova/…` tasks leave once their worktree is gone (the
//! archive keeps a pushed task's branch): one goes when no worktree has it
//! out and every commit of it is on the server or in the main checkout's
//! HEAD. Removed by compare-and-delete: a commit made meanwhile keeps it.

use super::git;
use super::source::{Found, How, Look, Scope, Source};
use crate::words::reclaim as w;
use nova_agent::{
    reclaim::Kind,
    worktree::{Tree, BRANCH},
};

pub struct Branches;

impl Source for Branches {
    fn kind(&self) -> Kind {
        Kind::Branch
    }

    fn find(&self, scope: &Scope, look: &mut Look) {
        for repo in &scope.repos {
            let Ok(refs) = git::git(repo, ["for-each-ref", "--format=%(refname:short) %(objectname)", &format!("refs/heads/{BRANCH}")]) else { continue };
            let Ok(head) = git::git(repo, ["rev-parse", "--verify", "HEAD^{commit}"]) else { continue };
            let out: Vec<String> = git::git(repo, ["worktree", "list", "--porcelain"])
                .unwrap_or_default()
                .lines()
                .filter_map(|l| l.strip_prefix("branch refs/heads/"))
                .map(String::from)
                .collect();
            for line in refs.lines() {
                let Some((name, sha)) = line.split_once(' ') else { continue };
                // A worktree's branch is its worktree's to tell.
                if out.iter().any(|b| b == name) {
                    continue;
                }
                let branch = Some(name.to_string());
                // A chat open on it gets its worktree made again from it.
                let tree = name.strip_prefix(BRANCH).map(|n| Tree::new(repo, n));
                if let Some(why) = tree.and_then(|t| scope.holds(&t.path)) {
                    look.leave(repo.clone(), branch, why);
                    continue;
                }
                match git::only_here(repo, sha, Some(head.trim())) {
                    Ok(0) => look.offer(repo.clone(), branch, w::branch_kept_elsewhere().into(), How::Branch(sha.to_string())),
                    Ok(n) => look.leave(repo.clone(), branch, w::only_here(n)),
                    Err(err) => look.leave(repo.clone(), branch, crate::words::tree::commits_uncounted(&err)),
                }
            }
        }
    }

    /// A branch takes nothing of its own: its commits are elsewhere too.
    fn size(&self, _: &Found) -> u64 {
        0
    }

    /// The worktree the branch was checked out in: a chat back from the
    /// archive gets it made again from this branch.
    fn guards(&self, found: &Found) -> std::path::PathBuf {
        crate::hub::worktree::lease::branch_home(&found.path, found.branch.as_deref().unwrap_or_default())
    }

    fn remove(&self, found: &Found, lease: &crate::hub::worktree::Lease) -> Result<(), String> {
        let (How::Branch(sha), Some(name)) = (&found.how, &found.branch) else { return Err(w::not_this_kind().into()) };
        lease.covers(&self.guards(found))?;
        git::git(&found.path, ["update-ref", "-d", &format!("refs/heads/{name}"), sha]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::super::git::tests::{commit, repo_at};
    use super::*;
    use nova_agent::wire::Base;

    #[test]
    fn a_branch_whose_commits_are_kept_elsewhere_goes_and_one_with_its_own_stays() {
        let dir = repo_at("reclaim-branches");
        let r = git::repo(&dir).unwrap().unwrap();
        let mut trees = Vec::new();
        for name in ["s1", "s2", "s3"] {
            let t = git::make(&dir, &r, name, Base::Head).unwrap();
            commit(&t.path, &format!("{name}.txt"));
            trees.push(t);
        }
        git::git(&dir, ["merge", "-q", "--ff-only", "nova/s1"]).unwrap();
        // s1 merged, s2 its own work, s3 still checked out.
        for t in &trees[..2] {
            git::remove(&crate::hub::worktree::Lease::for_test(&t.path), t, git::Branch::Keep).unwrap();
        }
        let scope = Scope { repos: vec![r.main.clone()], ..Default::default() };
        let mut look = Look::default();
        nova_words::lang::with(nova_words::lang::Lang::Ru, || Branches.find(&scope, &mut look));
        assert_eq!(look.found.iter().map(|f| f.branch.clone().unwrap()).collect::<Vec<_>>(), ["nova/s1"]);
        assert_eq!(look.left.iter().map(|l| (l.branch.clone().unwrap(), l.why.clone())).collect::<Vec<_>>(), [("nova/s2".to_string(), "1 коммит есть только здесь".to_string())]);
        // A commit made meanwhile keeps it.
        let mut stale = look.found[0].clone();
        stale.how = How::Branch("1".repeat(40));
        let lease = crate::hub::worktree::Lease::for_test(&Branches.guards(&look.found[0]));
        assert!(Branches.remove(&stale, &lease).is_err());
        Branches.remove(&look.found[0], &lease).unwrap();
        assert!(git::git(&dir, ["rev-parse", "--verify", "--quiet", "refs/heads/nova/s1"]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
