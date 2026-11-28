// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The one gate every step that destroys something of a checkout goes
//! through — a worktree removed, a branch deleted, a build (`target/`)
//! removed — whoever asks: the archive's tidy, «Освободить место»,
//! «Удалить навсегда», «Удалить рабочее дерево». The invariant it keeps:
//! **the worktree, the branch and the build of an open session are never
//! removed** (#1119).
//!
//! - **Asked right before, answered by the hub.** Those steps block on git
//!   and the disk, so they run on threads; what they decided from (a look,
//!   a list) may be old by the time they act: a chat came back from the
//!   archive and works there now. So a thread asks the hub for a [`Lease`]
//!   on the checkout ([`Gate::take`]) right before it acts, and the hub —
//!   the one owner of which sessions are open — answers it between two of
//!   its own messages: no open session works in or under that folder, and
//!   no other lease holds it. The thread then looks again under the lease
//!   and acts on what it sees then, never on the look before.
//! - **While a lease is held** nothing opens there: a session is not
//!   created in it, and a chat reopened from the archive waits for its
//!   worktree to be made again until the lease is let go ([`Hub::restore_tree`]
//!   parks it). The lease is let go when it is dropped ([`Msg::Removed`]).
//! - **Proof by type.** Every destroying function takes a `&Lease` and
//!   checks it covers what it destroys ([`Lease::covers`]); a lease is made
//!   only by the hub's answer. A new path that removes a tree cannot skip
//!   the check without the compiler saying so.
//! - **No timeout.** The answer comes as soon as the hub reads the request;
//!   a service stopping drops the request, and the thread is told so and
//!   destroys nothing.
//!
//! As Kubernetes' `pvc-protection` finalizer: the one owner of what is in
//! use decides at the moment of deletion, not the deleter from its own
//! earlier look; and as git's own `worktree lock` (which ours carry too),
//! but owned by the service, which knows what is open.

use crate::{actor::Msg, hub::Hub};
use nova_agent::worktree::Tree;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
};

/// What a thread asks the hub with: the hub's inbox.
#[derive(Clone)]
pub struct Gate(Sender<Msg>);

/// The hub's answer to a lease asked: granted, or why not.
pub type Answer = Sender<Result<(), String>>;

impl Gate {
    pub(in crate::hub) fn new(inbox: Sender<Msg>) -> Gate {
        Gate(inbox)
    }

    /// A lease on checkout `path` (a worktree's folder; for a branch alone,
    /// the folder its worktree has or would have, [`branch_home`]), once the
    /// hub says nothing open is there; else why not. Blocks until the hub
    /// answers.
    pub fn take(&self, path: &Path) -> Result<Lease, String> {
        self.take_as(path, None)
    }

    /// [`Gate::take`] for the archive's tidy of closed session `by`: its own
    /// command on archive does not hold the checkout from it.
    pub fn take_as(&self, path: &Path, by: Option<u64>) -> Result<Lease, String> {
        let (tx, rx) = mpsc::channel();
        self.0.send(Msg::Lease(path.to_path_buf(), by, tx)).map_err(|_| crate::words::tree::service_stopping().to_string())?;
        match rx.recv() {
            Ok(Ok(())) => Ok(Lease { path: path.to_path_buf(), inbox: Some(self.0.clone()) }),
            Ok(Err(why)) => Err(why),
            Err(_) => Err(crate::words::tree::service_stopping().into()),
        }
    }

    /// A gate whose every lease is granted: for the tests of a thread's
    /// work without a hub.
    #[cfg(test)]
    pub fn granting() -> Gate {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for msg in rx {
                if let Msg::Lease(_, _, answer) = msg {
                    let _ = answer.send(Ok(()));
                }
            }
        });
        Gate(tx)
    }
}

/// Leave to destroy what is in a checkout while it is held. Let go when
/// dropped.
pub struct Lease {
    path: PathBuf,
    inbox: Option<Sender<Msg>>,
}

impl Lease {
    /// Whether this lease holds `path` (what is about to be destroyed): the
    /// checkout itself or anything in it. Err: it does not, and nothing is
    /// to be done.
    pub fn covers(&self, path: &Path) -> Result<(), String> {
        if path.starts_with(&self.path) {
            Ok(())
        } else {
            tracing::error!(lease = %self.path.display(), path = %path.display(), "a removal outside its lease refused");
            Err(crate::words::tree::not_leased(&path.display()))
        }
    }

    /// A lease no hub gave: for the tests of git's and the disk's own steps.
    #[cfg(test)]
    pub fn for_test(path: &Path) -> Lease {
        Lease { path: path.to_path_buf(), inbox: None }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(inbox) = self.inbox.take() {
            let _ = inbox.send(Msg::Removed(std::mem::take(&mut self.path)));
        }
    }
}

/// The folder whose lease guards branch `name` of `repo`: the worktree
/// that branch is (or was) checked out in. A branch not of ours (not
/// `nova/…`) is guarded by the repository's own folder.
pub fn branch_home(repo: &Path, name: &str) -> PathBuf {
    name.strip_prefix(nova_agent::worktree::BRANCH).map_or_else(|| repo.to_path_buf(), |n| Tree::new(repo, n).path)
}

/// Whether a session working in `cwd` works in what `path` holds: `path`
/// is at or around its folder, or anywhere in its worktree (its build, a
/// folder beside the one it is in). A session in a repository's main
/// folder holds that folder, not the worktrees kept under it.
fn works_in(cwd: &str, path: &Path) -> bool {
    let cwd = Path::new(cwd);
    cwd.starts_with(path) || Tree::of(cwd).is_some_and(|t| path.starts_with(&t.path))
}

/// The checkouts leased now, and the reopened sessions whose worktree
/// waits for one to be let go.
#[derive(Default)]
pub struct Leases {
    held: HashSet<PathBuf>,
    parked: Vec<(u64, PathBuf)>,
}

impl Leases {
    /// What is leased at, in or around `path`.
    pub(in crate::hub) fn holds(&self, path: &Path) -> bool {
        self.held.iter().any(|h| path.starts_with(h) || h.starts_with(path))
    }

    pub(in crate::hub) fn paths(&self) -> impl Iterator<Item = &PathBuf> + '_ {
        self.held.iter()
    }

    /// Something is leased.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.held.is_empty()
    }

    /// Reopened session `id`'s worktree `path` is made again once its lease goes.
    pub(in crate::hub) fn park(&mut self, id: u64, path: PathBuf) {
        self.parked.retain(|(i, _)| *i != id);
        self.parked.push((id, path));
    }
}

impl Hub {
    /// Why nothing in checkout `path` may be destroyed now, or `None`: no
    /// open session works there, no other lease holds it, and no archive's
    /// command but that of `by` runs in it.
    fn lease_refusal(&self, path: &Path, by: Option<u64>) -> Option<String> {
        if self.leases.holds(path) {
            return Some(crate::words::tree::being_removed(&path.to_string_lossy()));
        }
        if let Some(s) = self.sessions.values().find(|s| works_in(&s.info.cwd, path)) {
            return Some(crate::words::tree::open_there(s.info.id));
        }
        self.settling.tidying(path, by).then(|| crate::words::tree::tidying().to_string())
    }

    /// A lease on `path` taken by the hub itself, for a request it answers
    /// from a thread («Удалить навсегда», «Удалить рабочее дерево»): held
    /// from the request on, so nothing opens there meanwhile.
    pub(in crate::hub) fn lease(&mut self, path: &Path) -> Result<Lease, String> {
        if let Some(why) = self.lease_refusal(path, None) {
            return Err(why);
        }
        self.leases.held.insert(path.to_path_buf());
        Ok(Lease { path: path.to_path_buf(), inbox: Some(self.inbox.clone()) })
    }

    /// A thread asks to destroy something in checkout `path` ([`Gate::take`]).
    pub fn on_lease(&mut self, path: PathBuf, by: Option<u64>, answer: Answer) {
        match self.lease_refusal(&path, by) {
            Some(why) => {
                tracing::info!(path = %path.display(), %why, "lease refused: the checkout stays");
                let _ = answer.send(Err(why));
            }
            None => {
                // Granted only when the thread still waits for it.
                if answer.send(Ok(())).is_ok() {
                    self.leases.held.insert(path);
                }
            }
        }
    }

    /// The lease on `path` is let go: what waited for it goes on.
    pub fn on_removed(&mut self, path: PathBuf) {
        self.leases.held.remove(&path);
        let (now, still): (Vec<_>, Vec<_>) = std::mem::take(&mut self.leases.parked).into_iter().partition(|(_, p)| !self.leases.holds(p));
        self.leases.parked = still;
        for (id, _) in now {
            match self.sessions.get(&id).map(|s| s.info.cwd.clone()) {
                Some(cwd) => self.restore_tree(id, &cwd, None),
                // Archived again while it waited: who waits for its worktree hears so.
                None => {
                    if let Some(super::After::Restore(Some(reply))) = self.preparing.remove(&id) {
                        let _ = reply.send(nova_agent::wire::Message::Error { message: format!("session {id} was archived again meanwhile") });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::{Message, Request};

    fn ask(w: &mut World, path: &Path) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        w.hub.on_lease(path.to_path_buf(), None, tx);
        rx.recv().unwrap()
    }

    #[test]
    fn a_checkout_an_open_session_works_in_is_never_leased_and_one_lease_at_a_time() {
        let mut w = World::new(scratch());
        let tree = Tree::new(Path::new("/r"), "s9");
        let id = w.create();
        w.hub.sessions.get_mut(&id).unwrap().info.cwd = tree.path.join("src").to_string_lossy().into_owned();
        assert!(ask(&mut w, &tree.path).is_err(), "a session works under it");
        assert!(ask(&mut w, &tree.path.join("target")).is_err(), "nor its build");
        assert!(!w.hub.leases.busy());
        let other = Tree::new(Path::new("/r"), "s10");
        assert_eq!(ask(&mut w, &other.path), Ok(()));
        assert!(ask(&mut w, &other.path.join("target")).is_err(), "held already");
        assert!(matches!(w.ask(Request::Create {
            provider: nova_agent::Provider::CLAUDE,
            cwd: other.path.to_string_lossy().into_owned(),
            model: None,
            autonomy: nova_agent::Autonomy::Auto,
            profile: None,
            role: nova_agent::wire::Role::Chat,
            parent: None,
        }), Message::Error { .. }), "no session is made in a leased checkout");
        w.hub.on_removed(other.path.clone());
        assert!(!w.hub.leases.busy());
    }

    #[test]
    fn a_lease_covers_its_checkout_only_and_a_branch_is_guarded_by_its_worktree() {
        let lease = Lease::for_test(Path::new("/r/.nova/worktrees/s1"));
        assert!(lease.covers(Path::new("/r/.nova/worktrees/s1/target")).is_ok());
        assert!(lease.covers(Path::new("/r/.nova/worktrees/s10")).is_err(), "a neighbour whose name starts the same");
        assert_eq!(branch_home(Path::new("/r"), "nova/s1"), PathBuf::from("/r/.nova/worktrees/s1"));
        assert_eq!(branch_home(Path::new("/r"), "main"), PathBuf::from("/r"));
    }

    #[test]
    fn a_dropped_lease_tells_the_hub_and_a_stopped_hub_grants_nothing() {
        let (tx, rx) = mpsc::channel();
        let gate = Gate::new(tx);
        let path = PathBuf::from("/r/.nova/worktrees/s1");
        let asker = std::thread::spawn({
            let (gate, path) = (gate.clone(), path.clone());
            move || gate.take(&path).map(drop)
        });
        let Msg::Lease(asked, _, answer) = rx.recv().unwrap() else { panic!() };
        assert_eq!(asked, path);
        answer.send(Ok(())).unwrap();
        asker.join().unwrap().unwrap();
        assert!(matches!(rx.recv().unwrap(), Msg::Removed(p) if p == path), "let go when dropped");
        drop(rx);
        assert!(gate.take(&path).is_err(), "no hub: nothing is destroyed");
    }
}
