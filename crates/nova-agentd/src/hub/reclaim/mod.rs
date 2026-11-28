// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место» ([`Request::Reclaim`], `docs/brain-ui/sessions.md`):
//! what sessions and tasks leave on the disk, found, sized and removed on
//! demand — the Помощник's page, Settings → Помощник, `nova-mcp`'s
//! `free_space`. Nothing here runs by itself: no timer, no watch.
//!
//! - **Sources** ([`Source`]: find → size → remove): the worktrees of
//!   closed sessions and tasks ([`trees::Worktrees`]), the branches of
//!   pushed or merged tasks ([`branches::Branches`]), Cargo's `target/` in
//!   the worktrees that stay ([`trees::Targets`]), stopped copies of
//!   NovaOS ([`sandboxes::Sandboxes`]). A new kind of leftover is a source
//!   and a line in [`sources`].
//! - **One set of rules** ([`Scope::holds`]) before any source offers
//!   anything: the main folder of a project, a folder an open session or a
//!   running program works in or runs from, the promote worktree and the
//!   installed NovaOS stay, and the source says why. A source that cannot
//!   tell (git fails) leaves it and says so.
//! - **A look, then a choice.** `dry_run` lists; a removal takes ids from
//!   that list and looks again first, so what changed meanwhile (a commit,
//!   a chat reopened, a copy started) stays. Each removal is made under a
//!   lease from the hub on its checkout ([`Source::guards`],
//!   `worktree/lease`): one where an open session works is never removed,
//!   however old the look.
//! - **Off the actor.** git, `/proc`, sizing and removing run on a thread
//!   of their own; sizes are measured on a few at once. The reply goes
//!   straight to the asker; the hub only hears the leases asked and let go
//!   ([`Msg::Removed`]) and that the sweep ended ([`Msg::Reclaimed`]). One sweep at a time. No timeout: a `target/` of
//!   20 GB takes as long as the disk takes, and the asker waits for it.
//!
//! [`Request::Reclaim`]: nova_agent::wire::Request::Reclaim
//! [`Msg::Removed`]: crate::actor::Msg::Removed
//! [`Msg::Reclaimed`]: crate::actor::Msg::Reclaimed

mod branches;
pub(super) mod one;
mod sandboxes;
mod source;
mod trees;

use super::worktree::{git, Gate};
use super::Hub;
use crate::actor::Msg;
use nova_agent::{
    reclaim::{self, Item, Kind, Report, Spared},
    wire::Message,
    worktree::Tree,
};
pub(super) use source::{Found, Look, Source};
pub(super) use source::Scope;
#[cfg(test)]
pub(super) use trees::Targets;
use std::{
    path::PathBuf,
    sync::mpsc::Sender,
};

/// The most folders sized at once: sizing is reading directories, and a
/// few readers keep a disk busy without starving the sessions' own work.
const SIZERS: usize = 4;

/// Every source, in the order the page lists them.
pub(in crate::hub) fn sources() -> Vec<Box<dyn Source>> {
    vec![Box::new(trees::Worktrees), Box::new(branches::Branches), Box::new(trees::Targets), Box::new(sandboxes::Sandboxes)]
}

impl Hub {
    /// Request::Reclaim: look (and remove `ids`) on a thread; the reply
    /// comes from it.
    pub(super) fn reclaim(&mut self, dry_run: bool, ids: Vec<String>, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if self.reclaiming {
            return Err(crate::words::reclaim::already().into());
        }
        let scope = self.reclaim_scope();
        let remove = (!dry_run).then_some(ids);
        let (inbox, gate) = (self.inbox.clone(), self.gate());
        let spawned = std::thread::Builder::new().name("nova-agentd-reclaim".into()).spawn(move || {
            let report = sweep(&sources(), &with_disk(scope), remove.as_deref(), &gate);
            tracing::info!(found = report.found.len(), removed = report.removed.len(), freed = report.freed, failed = report.failed.len(), "reclaim");
            let _ = inbox.send(Msg::Reclaimed);
            let _ = reply.send(Message::Reclaimed { report: Box::new(report) });
        });
        spawned.map_err(|e| crate::words::tree::thread_failed(&e))?;
        self.reclaiming = true;
        Ok(None)
    }

    /// The sweep ended ([`Msg::Reclaimed`]).
    pub fn on_reclaimed(&mut self) {
        self.reclaiming = false;
    }

    /// What the hub knows the sweep must leave, and where to begin looking:
    /// no disk is read here.
    pub(super) fn reclaim_scope(&self) -> Scope {
        let cwds = self.sessions.values().map(|s| PathBuf::from(&s.info.cwd));
        let busy: Vec<PathBuf> = cwds.chain(self.leases.paths().cloned()).chain(self.settling.paths()).collect();
        let mut roots: Vec<PathBuf> = busy.iter().map(|p| Tree::of(p).map_or_else(|| p.clone(), |t| t.repo)).collect();
        roots.extend(self.projects().unwrap_or_default().into_iter().flat_map(|p| p.folders).map(PathBuf::from));
        let state = nova_paths::xdg::state_home();
        let mut sealed = vec![state.join("nova").join("promote"), PathBuf::from("/usr/lib/novaos")];
        sealed.extend(std::env::current_exe().ok());
        Scope { repos: roots, busy, sealed, programs: Vec::new(), sandboxes: state.join("nova-sandbox") }
    }
}

/// `scope` as the disk has it: the folders it begins from and every git
/// repository in `~/projects` read as their repositories' main folders,
/// the programs running now. On the sweep's thread.
pub(super) fn with_disk(mut scope: Scope) -> Scope {
    let projects = nova_paths::xdg::agents_home().join("projects");
    let listed = std::fs::read_dir(&projects).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    let folders = scope.repos.drain(..).chain(listed).filter(|p| p.is_dir());
    let mut mains: Vec<PathBuf> = folders.filter_map(|p| git::repo(&p).ok().flatten()).map(|r| r.main).collect();
    mains.sort();
    mains.dedup();
    scope.repos = mains;
    scope.programs = source::programs();
    scope
}

/// Look with every source; remove the found items `remove` names, sized
/// first, each under a lease from `gate`; size the rest. What is in
/// another found folder is counted there.
pub(in crate::hub) fn sweep(sources: &[Box<dyn Source>], scope: &Scope, remove: Option<&[String]>, gate: &Gate) -> Report {
    let mut found: Vec<(usize, Found)> = Vec::new();
    let mut spared = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let mut look = Look::default();
        source.find(scope, &mut look);
        found.extend(look.found.into_iter().map(|f| (i, f)));
        let kind = source.kind();
        spared.extend(look.left.into_iter().map(|l| Spared { kind, path: l.path.to_string_lossy().into_owned(), branch: l.branch, why: l.why }));
    }
    let folders: Vec<PathBuf> = found.iter().filter(|(i, _)| sources[*i].kind() != Kind::Branch).map(|(_, f)| f.path.clone()).collect();
    found.retain(|(i, f)| sources[*i].kind() == Kind::Branch || !folders.iter().any(|p| p != &f.path && f.path.starts_with(p)));
    let sizes = sized(sources, &found);
    let mut items: Vec<Item> = found.iter().zip(&sizes).map(|((i, f), &bytes)| item(sources[*i].kind(), f, bytes)).collect();
    let mut report = Report::default();
    if let Some(chosen) = remove {
        for id in chosen {
            let Some(at) = items.iter().position(|it| &it.id == id) else {
                let left = spared.iter().find(|s| reclaim::id(s.kind, &s.path, s.branch.as_deref()) == *id);
                let why = left.map_or_else(|| crate::words::reclaim::gone().to_string(), |s| s.why.clone());
                report.failed.push((id.clone(), why));
                continue;
            };
            let (i, f) = &found[at];
            match gate.take(&sources[*i].guards(f)).and_then(|lease| sources[*i].remove(f, &lease)) {
                Ok(()) => {
                    tracing::info!(id, bytes = items[at].bytes, "reclaim: removed");
                    report.freed += items[at].bytes;
                    report.removed.push(id.clone());
                    found.remove(at);
                    items.remove(at);
                }
                Err(err) => {
                    tracing::warn!(id, %err, "reclaim: not removed");
                    report.failed.push((id.clone(), err));
                }
            }
        }
    }
    items.sort_by_key(|it| std::cmp::Reverse(it.bytes));
    report.found = items;
    report.spared = spared;
    report
}

fn item(kind: Kind, f: &Found, bytes: u64) -> Item {
    let path = f.path.to_string_lossy().into_owned();
    Item { id: reclaim::id(kind, &path, f.branch.as_deref()), kind, path, branch: f.branch.clone(), bytes, why: f.why.clone() }
}

/// Each found item's size, a few measured at once ([`SIZERS`]).
fn sized(sources: &[Box<dyn Source>], found: &[(usize, Found)]) -> Vec<u64> {
    if found.is_empty() {
        return Vec::new();
    }
    let per = found.len().div_ceil(SIZERS);
    std::thread::scope(|s| {
        let parts: Vec<_> = found.chunks(per).map(|part| s.spawn(move || part.iter().map(|(i, f)| sources[*i].size(f)).collect::<Vec<u64>>())).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::source::How;
    use super::*;
    use std::sync::Mutex;

    /// A source of folders under a root, which it removes by name.
    struct Folders {
        kind: Kind,
        offers: Vec<PathBuf>,
        removed: Mutex<Vec<PathBuf>>,
    }

    impl Source for Folders {
        fn kind(&self) -> Kind {
            self.kind
        }
        fn find(&self, scope: &Scope, look: &mut Look) {
            for p in &self.offers {
                match scope.holds(p) {
                    Some(why) => look.leave(p.clone(), None, why),
                    None => look.offer(p.clone(), None, "можно".into(), How::Folder),
                }
            }
        }
        fn size(&self, f: &Found) -> u64 {
            f.path.as_os_str().len() as u64
        }
        fn remove(&self, f: &Found, lease: &crate::hub::worktree::Lease) -> Result<(), String> {
            lease.covers(&f.path)?;
            self.removed.lock().unwrap().push(f.path.clone());
            Ok(())
        }
    }

    fn folders(kind: Kind, offers: &[&str]) -> Box<dyn Source> {
        Box::new(Folders { kind, offers: offers.iter().map(PathBuf::from).collect(), removed: Mutex::default() })
    }

    #[test]
    fn a_look_removes_nothing_and_a_removal_only_what_was_chosen_and_still_goes() {
        let sources = vec![folders(Kind::Worktree, &["/r/.nova/worktrees/s1", "/r/.nova/worktrees/s22"]), folders(Kind::Target, &["/r/.nova/worktrees/s1/target", "/r/.nova/worktrees/s3/target"])];
        let scope = Scope { repos: vec!["/r".into()], busy: vec!["/r/.nova/worktrees/s3/target".into()], ..Default::default() };
        let look = sweep(&sources, &scope, None, &Gate::granting());
        let ids: Vec<&str> = look.found.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["worktree:/r/.nova/worktrees/s22", "worktree:/r/.nova/worktrees/s1"], "the biggest first; s1's target is counted in s1");
        assert!(look.removed.is_empty() && look.freed == 0);
        assert_eq!(look.spared.len(), 1, "s3's target: a chat works there");
        let chosen = vec!["worktree:/r/.nova/worktrees/s1".to_string(), "target:/r/.nova/worktrees/s3/target".to_string(), "sandbox:/x".to_string()];
        let done = nova_words::lang::with(nova_words::lang::Lang::Ru, || sweep(&sources, &scope, Some(&chosen), &Gate::granting()));
        assert_eq!(done.removed, ["worktree:/r/.nova/worktrees/s1"]);
        assert_eq!(done.freed, "/r/.nova/worktrees/s1".len() as u64);
        assert_eq!(done.found.len(), 1, "what is left");
        assert_eq!(done.failed.len(), 2);
        assert!(done.failed[0].1.contains("чат"), "the reason it is spared: {:?}", done.failed);
    }


    #[test]
    fn a_branch_is_no_folder_of_its_repository() {
        let sources = vec![folders(Kind::Branch, &["/r"]), folders(Kind::Worktree, &["/r/.nova/worktrees/s1"])];
        let scope = Scope::default();
        let look = sweep(&sources, &scope, None, &Gate::granting());
        assert_eq!(look.found.len(), 2, "the worktree is not counted in the branch's repository");
    }
}
