// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg-session-management on top of the layout snapshot: a client that
//! names its windows in a session gets them back where they were by those
//! names — after a restart of NovaOS, and on its own next start too (the
//! way mutter keeps them, docs/UPDATES.md §4d). The protocol's objects are
//! `crate::handlers::xdg_session`'s; what a session holds is kept here, in
//! the snapshot's file, as windows with [`Key::Session`] keys.
//!
//! A session is the client's while its object lives; a second client
//! asking for it takes it over and the first hears `replaced`. A window
//! the app closes keeps its place under its name: that is what a next
//! start restores.

use super::{key::Key, place};
use crate::state::NovaState;
use nova_core::WindowId;
use crate::handlers::xdg_session::{Session, Toplevel};
use smithay::reexports::wayland_server::backend::ClientId;
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How long a session nobody uses is kept: an app not started for three
/// months opens its windows where NovaOS puts new ones, as a first start
/// would, and the snapshot does not keep every app that was ever tried.
pub const KEEP: Duration = Duration::from_secs(90 * 24 * 3600);
/// The most sessions kept at all. A client can ask for new ones without
/// end, and each is a line of the snapshot, written whole on every save:
/// past this many, the ones unused the longest go.
const MAX_KEPT: usize = 512;
/// The most sessions one client holds at a time; asking for more, it
/// loses the one it used longest ago, as if another client had taken it.
const MAX_HELD: usize = 32;

/// The sessions to forget so that at most `max` of `sessions` (id → last
/// used) stay: the longest unused first, never one `held` by a client.
fn overflow(sessions: &BTreeMap<String, u64>, max: usize, held: impl Fn(&str) -> bool) -> Vec<String> {
    let mut idle: Vec<(u64, &String)> = sessions.iter().filter(|(id, _)| !held(id)).map(|(id, at)| (*at, id)).collect();
    idle.sort();
    idle.into_iter().take(sessions.len().saturating_sub(max)).map(|(_, id)| id.clone()).collect()
}

/// Of the sessions a client holds (id, last used), the one to take from it
/// before it gets another: none while it holds fewer than `max`.
fn least_used(held: &[(String, u64)], max: usize) -> Option<&str> {
    (held.len() >= max).then(|| held.iter().min_by_key(|(id, at)| (*at, id.as_str())).map(|(id, _)| id.as_str())).flatten()
}

/// The sessions in use, by id: their client and object.
#[derive(Default)]
pub struct Live {
    sessions: HashMap<String, (ClientId, Session)>,
    /// Windows asked to be restored, until their first configure.
    restoring: HashMap<WindowId, Toplevel>,
}

impl Live {
    /// Window `id` closed before it was restored.
    pub fn forget(&mut self, id: WindowId) {
        self.restoring.remove(&id);
    }
}

/// What `get_session` came to.
pub enum Got {
    /// A session it knew: its windows can be restored.
    Restored,
    /// A new session, by this id.
    Created(String),
    /// The client uses that session already: a protocol error.
    InUse,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A new session's id: 128 random bits, so that no client guesses another's.
fn new_id() -> String {
    let mut bytes = [0u8; 16];
    if let Err(err) = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)) {
        tracing::warn!(%err, "session ids from the clock: no /dev/urandom");
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        bytes = (t ^ (std::process::id() as u128) << 64).to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl NovaState {
    /// `client` asks for session `id` (none: a new one) as `session`.
    pub fn session_get(&mut self, client: ClientId, session: Session, id: Option<String>) -> Got {
        let known = id.filter(|id| self.layout.sessions.contains_key(id));
        let restored = known.is_some();
        let id = match known {
            Some(id) => {
                if let Some((owner, old)) = self.layout.live.sessions.get(&id) {
                    if *owner == client {
                        return Got::InUse;
                    }
                    old.replaced();
                    self.session_freeze(&id);
                }
                id
            }
            None => new_id(),
        };
        self.session_make_room(&client);
        self.layout.sessions.insert(id.clone(), now());
        self.layout.live.sessions.insert(id.clone(), (client, session));
        let live = &self.layout.live.sessions;
        for old in overflow(&self.layout.sessions, MAX_KEPT, |id| live.contains_key(id)) {
            self.session_remove(&old);
        }
        self.layout_changed();
        if restored {
            Got::Restored
        } else {
            Got::Created(id)
        }
    }

    /// `client` is about to get one more session: holding [`MAX_HELD`]
    /// already, it loses the one it used longest ago.
    fn session_make_room(&mut self, client: &ClientId) {
        let used = |id: &String| self.layout.sessions.get(id).copied().unwrap_or(0);
        let live = &self.layout.live.sessions;
        let held: Vec<(String, u64)> = live.iter().filter(|(_, (owner, _))| owner == client).map(|(id, _)| (id.clone(), used(id))).collect();
        let Some(id) = least_used(&held, MAX_HELD).map(str::to_owned) else { return };
        if let Some((_, old)) = self.layout.live.sessions.remove(&id) {
            old.replaced();
            self.session_freeze(&id);
            self.session_forget_empty(&id);
        }
    }

    /// The session object of `id` is gone (destroyed, or its client left):
    /// its windows keep the places they have now and are not followed.
    pub fn session_ended(&mut self, id: &str, session: &Session) {
        if self.layout.live.sessions.get(id).is_some_and(|(_, s)| s == session) {
            self.layout.live.sessions.remove(id);
            self.session_freeze(id);
            self.session_forget_empty(id);
        }
    }

    /// A session nobody holds that named no window keeps nothing to come
    /// back to: it is not kept either.
    fn session_forget_empty(&mut self, id: &str) {
        let named = self.layout.pending.iter().any(|e| matches!(&e.key, Key::Session { session, .. } if session == id));
        if !named && self.layout.sessions.remove(id).is_some() {
            self.layout_changed();
        }
    }

    /// The client removed session `id`: nothing of it is kept.
    pub fn session_remove(&mut self, id: &str) {
        self.layout.live.sessions.remove(id);
        self.layout.sessions.remove(id);
        self.layout.keys.retain(|_, k| !matches!(k, Key::Session { session, .. } if session == id));
        self.layout.pending.retain(|e| !matches!(&e.key, Key::Session { session, .. } if session == id));
        self.layout_changed();
    }

    /// Window `window` is `name` in session `id`, followed from now on.
    /// `restore`: put it where that name was (at its first configure,
    /// telling `handle`). Err: the name is another window's already.
    pub fn session_toplevel(&mut self, id: &str, window: WindowId, name: String, restore: Option<Toplevel>) -> Result<(), &'static str> {
        let key = Key::Session { session: id.to_owned(), name };
        if self.layout.keys.iter().any(|(w, k)| *k == key && *w != window) {
            return Err("name_in_use");
        }
        if self.layout.keys.get(&window).is_some_and(|k| matches!(k, Key::Session { .. })) {
            return Err("already_added");
        }
        match restore {
            Some(handle) => {
                self.layout.live.restoring.insert(window, handle);
            }
            // A new start from an empty state: what was kept by that name is forgotten.
            None => self.layout.pending.retain(|e| e.key != key),
        }
        self.layout.keys.insert(window, key);
        self.layout_changed();
        Ok(())
    }

    /// The client forgets `name` in session `id`.
    pub fn session_forget(&mut self, id: &str, name: &str) {
        let gone = |k: &Key| matches!(k, Key::Session { session, name: n } if session == id && n == name);
        self.layout.keys.retain(|_, k| !gone(k));
        self.layout.pending.retain(|e| !gone(&e.key));
        self.layout_changed();
    }

    /// `name` in session `id` is called `to` from now on.
    pub fn session_rename(&mut self, id: &str, name: &str, to: String) -> Result<(), &'static str> {
        let new = Key::Session { session: id.to_owned(), name: to };
        if self.layout.keys.values().any(|k| *k == new) {
            return Err("name_in_use");
        }
        let old = Key::Session { session: id.to_owned(), name: name.to_owned() };
        for k in self.layout.keys.values_mut().filter(|k| **k == old) {
            *k = new.clone();
        }
        self.layout_changed();
        Ok(())
    }

    /// Before window `window`'s first configure: restored, if its client
    /// asked and its name was known — the toplevel session hears so.
    /// Returns whether it was its client's to restore.
    pub(super) fn session_restore(&mut self, window: WindowId) -> bool {
        let Some(handle) = self.layout.live.restoring.remove(&window) else { return false };
        let Some(key) = self.layout.keys.get(&window).cloned() else { return true };
        if let Some(i) = self.layout.pending.iter().position(|e| e.key == key) {
            let entry = self.layout.pending.remove(i);
            self.exec_still(place::commands(self.wm.desktop(), window, &entry));
            handle.restored();
        }
        true
    }

    /// The windows of session `id` keep the places they have now, as
    /// entries, and are not followed any more.
    fn session_freeze(&mut self, id: &str) {
        let windows: Vec<(WindowId, Key)> = self.layout.keys.iter().filter(|(_, k)| matches!(k, Key::Session { session, .. } if session == id)).map(|(w, k)| (*w, k.clone())).collect();
        self.layout_keep(&windows);
        self.layout.keys.retain(|_, k| !matches!(k, Key::Session { session, .. } if session == id));
    }

    /// `windows` are going (closed, or no longer followed): their places
    /// are kept as they are now, for them to come back to.
    pub(super) fn layout_keep(&mut self, windows: &[(WindowId, Key)]) {
        let (entries, _) = place::take(self.wm.desktop(), windows);
        for entry in entries {
            self.layout.pending.retain(|e| e.key != entry.key);
            self.layout.pending.push(entry);
        }
        self.layout_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_asked_for_without_end_do_not_pile_up() {
        // #941: every `get_session` without an id added a session kept for
        // 90 days, written out with the whole snapshot on every save.
        let mut sessions: BTreeMap<String, u64> = (0..10u64).map(|i| (format!("s{i}"), 100 + i)).collect();
        assert!(overflow(&sessions, 10, |_| false).is_empty(), "room for all");
        sessions.insert("new".into(), 500);
        assert_eq!(overflow(&sessions, 10, |_| false), ["s0"], "the one unused the longest goes");
        assert_eq!(overflow(&sessions, 10, |id| id == "s0"), ["s1"], "never one a client holds");
        assert_eq!(overflow(&sessions, 8, |id| id == "s0" || id == "s2"), ["s1", "s3", "s4"]);
        assert!(overflow(&sessions, 3, |_| true).is_empty(), "all held: their clients are bounded on their own");
        // One client holds only so many at a time.
        let held: Vec<(String, u64)> = (0..4u64).map(|i| (format!("h{i}"), 50 - i)).collect();
        assert_eq!(least_used(&held, 5), None);
        assert_eq!(least_used(&held, 4), Some("h3"), "at the limit: its longest unused makes room");
    }

    #[test]
    fn new_ids_are_long_and_differ() {
        let (a, b) = (new_id(), new_id());
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
