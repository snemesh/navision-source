// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Track successful settings revisions in memory so startup acceptance needs no I/O.

use nova_agent::dispatcher_settings::{Command, Revision, Scope, Snapshot, store::Store};
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}};

/// One adapter shared by request workers and startup workers. No lock is held
/// across persistence; completion reads only the two atomic revision markers.
pub(in crate::hub) struct Tracked {
    source: Arc<dyn Store>,
    revisions: Mutex<HashMap<String, Arc<AtomicU64>>>,
}

pub(in crate::hub) fn settings_store(source: Arc<dyn Store>) -> Arc<Tracked> {
    Arc::new(Tracked { source, revisions: Mutex::new(HashMap::new()) })
}

pub(in crate::hub) struct Fresh {
    own: Arc<AtomicU64>,
    defaults: Option<Arc<AtomicU64>>,
    expected: Revision,
}

impl Fresh {
    pub(super) fn is_current(&self) -> bool {
        self.own.load(Ordering::Acquire) == self.expected.own
            && self.defaults.as_ref().is_none_or(|r| r.load(Ordering::Acquire) == self.expected.defaults)
    }
}

impl Tracked {
    pub(in crate::hub) fn execute(&self, command: Command, at_ms: i64) -> Result<Snapshot, String> {
        let snapshot = self.source.execute(command, at_ms)?;
        self.freshness(&snapshot);
        Ok(snapshot)
    }

    pub(super) fn freshness(&self, snapshot: &Snapshot) -> Fresh {
        let own = self.marker(&snapshot.record.scope);
        // A delayed Get must never roll a successful newer Save back.
        own.fetch_max(snapshot.saved.own, Ordering::AcqRel);
        // A project's Dispatcher has the defaults' edits of the built-in text even when it inherits no rules.
        let defaults = matches!(snapshot.record.scope, Scope::Project { .. }).then(|| self.marker(&Scope::Defaults));
        if let Some(defaults) = &defaults {
            defaults.fetch_max(snapshot.saved.defaults, Ordering::AcqRel);
        }
        Fresh { own, defaults, expected: snapshot.saved.clone() }
    }

    fn marker(&self, scope: &Scope) -> Arc<AtomicU64> {
        let key = match scope {
            Scope::System => "system".into(), Scope::Defaults => "defaults".into(), Scope::Project { id } => format!("project:{id}"),
        };
        self.revisions.lock().unwrap_or_else(|p| p.into_inner()).entry(key).or_default().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::dispatcher_settings::{Catalog, Settings};

    struct Memory(Mutex<Catalog>);
    impl Store for Memory {
        fn execute(&self, command: Command, _: i64) -> Result<Snapshot, String> {
            let mut catalog = self.0.lock().unwrap();
            match command {
                Command::Get { scope } => Ok(catalog.snapshot(&scope)),
                Command::Save { scope, expected_revision, settings, reason } => catalog.save(scope, expected_revision, settings, reason, 0),
                _ => Err("unsupported test command".into()),
            }
        }
    }

    #[test]
    fn queued_completion_is_invalidated_by_its_scope_or_inherited_defaults_only() {
        let store = settings_store(Arc::new(Memory(Mutex::default())));
        let scope = Scope::Project { id: "p".into() };
        let snapshot = store.execute(Command::Get { scope: scope.clone() }, 0).unwrap();
        let fresh = store.freshness(&snapshot);
        store.execute(Command::Save { scope: Scope::System, expected_revision: 0,
            settings: Settings { instructions: "system".into(), ..Default::default() }, reason: "system only".into() }, 0).unwrap();
        assert!(fresh.is_current(), "unrelated system changes cannot invalidate this project");
        store.execute(Command::Save { scope: Scope::Defaults, expected_revision: 0,
            settings: Settings { instructions: "defaults".into(), ..Default::default() }, reason: "shared rules".into() }, 0).unwrap();
        assert!(!fresh.is_current());
        let snapshot = store.execute(Command::Get { scope: scope.clone() }, 0).unwrap();
        let fresh = store.freshness(&snapshot);
        store.execute(Command::Save { scope, expected_revision: 0,
            settings: Settings { instructions: "own".into(), ..Default::default() }, reason: "own rules".into() }, 0).unwrap();
        assert!(!fresh.is_current());
        assert!(!store.freshness(&snapshot).is_current(), "a delayed old Get cannot roll the marker back");
    }
}
