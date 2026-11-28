// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! polkitd coming and going: a package upgrade or `systemctl restart
//! polkit` drops every agent polkitd knew, and the new polkitd has a new
//! name on the bus. The bus says so in `NameOwnerChanged`; [`Watch`] turns
//! each change into what the agent does (trust the new name, cancel the
//! old polkitd's requests, register again), and [`spawn`] is the thread
//! that sleeps on those signals and does it.

use super::{object::Trusted, AUTHORITY};
use crate::driver::Input;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};
use zbus::blocking::{fdo::NameOwnerChangedIterator, Connection};

/// What a change of polkitd's owner asks for, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Only this name may call the agent now (none: nobody).
    Trust(Option<String>),
    /// The old polkitd's requests are void: their dialogs close.
    CancelAll,
    /// Register with the new polkitd: it knows nothing of the agent.
    Register,
}

/// Who owns polkitd's name, as far as the agent knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    owner: Option<String>,
}

impl Watch {
    /// `owner` is polkitd's name the agent registered with.
    pub fn new(owner: Option<String>) -> Self {
        Self { owner }
    }

    /// polkitd's name is now owned by `new` (none or empty: polkitd left).
    /// The same owner again (a signal from before the agent registered)
    /// changes nothing.
    pub fn owner_changed(&mut self, new: Option<&str>) -> Vec<Action> {
        let new = new.filter(|n| !n.is_empty()).map(str::to_owned);
        if new == self.owner {
            return Vec::new();
        }
        let had = std::mem::replace(&mut self.owner, new.clone()).is_some();
        let mut actions = vec![Action::Trust(new.clone())];
        if had {
            actions.push(Action::CancelAll);
        }
        if new.is_some() {
            actions.push(Action::Register);
        }
        actions
    }
}

/// Registers the agent with whoever owns polkitd's name now.
pub type Register = Box<dyn Fn(&Connection) -> Result<(), super::RegisterError> + Send>;

/// What the watcher thread works with.
pub struct Watcher {
    pub conn: Connection,
    /// Subscribed before the agent read polkitd's name, so no change is missed.
    pub changes: NameOwnerChangedIterator,
    pub watch: Watch,
    pub trusted: Arc<Trusted>,
    pub to_driver: Sender<Input>,
    pub register: Register,
    /// False once the agent unregistered on its way out: no registering again.
    pub active: Arc<AtomicBool>,
}

/// Starts the thread; it sleeps until the bus reports a change of
/// polkitd's owner, and ends with the connection.
pub fn spawn(w: Watcher) -> std::io::Result<()> {
    std::thread::Builder::new().name("polkitd-watch".into()).spawn(move || run(w)).map(drop)
}

fn run(mut w: Watcher) {
    for signal in &mut w.changes {
        let Ok(args) = signal.args() else { continue };
        if args.name().as_str() != AUTHORITY {
            continue;
        }
        let new = args.new_owner().as_ref().map(|n| n.as_str().to_owned());
        for action in w.watch.owner_changed(new.as_deref()) {
            match action {
                Action::Trust(name) => {
                    tracing::info!(owner = ?name, "polkitd changed on the bus");
                    w.trusted.set(name);
                }
                Action::CancelAll => {
                    let _ = w.to_driver.send(Input::PolkitGone);
                }
                Action::Register if w.active.load(Ordering::SeqCst) => match (w.register)(&w.conn) {
                    Ok(()) => tracing::info!("registered again with the restarted polkitd"),
                    Err(err) => tracing::warn!(%err, "cannot register with the restarted polkitd"),
                },
                Action::Register => {}
            }
        }
    }
    tracing::info!("the system bus is gone; no more watching polkitd");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trust(n: &str) -> Action {
        Action::Trust(Some(n.into()))
    }

    #[test]
    fn a_restart_cancels_then_registers_again() {
        let mut w = Watch::new(Some(":1.5".into()));
        assert_eq!(w.owner_changed(None), [Action::Trust(None), Action::CancelAll]);
        assert_eq!(w.owner_changed(Some(":1.9")), [trust(":1.9"), Action::Register]);
        assert_eq!(w, Watch::new(Some(":1.9".into())));
    }

    #[test]
    fn an_empty_owner_means_polkitd_left() {
        let mut w = Watch::new(Some(":1.5".into()));
        assert_eq!(w.owner_changed(Some("")), [Action::Trust(None), Action::CancelAll]);
        assert!(w.owner_changed(Some("")).is_empty(), "already gone");
    }

    #[test]
    fn the_same_owner_again_changes_nothing() {
        let mut w = Watch::new(Some(":1.5".into()));
        assert!(w.owner_changed(Some(":1.5")).is_empty());
    }

    #[test]
    fn a_new_owner_at_once_does_everything() {
        let mut w = Watch::new(Some(":1.5".into()));
        assert_eq!(w.owner_changed(Some(":1.7")), [trust(":1.7"), Action::CancelAll, Action::Register]);
    }

    #[test]
    fn polkitd_coming_for_the_first_time_has_nothing_to_cancel() {
        let mut w = Watch::new(None);
        assert_eq!(w.owner_changed(Some(":1.3")), [trust(":1.3"), Action::Register]);
    }
}
