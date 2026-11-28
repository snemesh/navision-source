// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session bus as the service uses it: one connection whose calls give
//! up after [`TIMEOUT`] (a hung program cannot stall the tray), method
//! calls with errors as text, and match rules added only while wanted —
//! counted, so two users of one rule share it and the last one removes it.

use std::{collections::HashMap, time::Duration};
use zbus::{
    blocking::{connection, Connection},
    message::Message,
    object_server::Interface,
    zvariant::DynamicType,
};

/// How long a call may take before it is given up.
pub const TIMEOUT: Duration = Duration::from_secs(3);

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";

/// The session bus with the call timeout and `object` served at `path`.
pub fn connect<I: Interface>(path: &'static str, object: I) -> zbus::Result<Connection> {
    serving(connection::Builder::session()?, path, object)
}

/// The connection of `builder` with the call timeout and `object` at `path`,
/// answering from its first message: the builder waits until zbus's
/// dispatcher of calls listens. `object_server().at()` on a built connection
/// only spawns that dispatcher, and a call that comes before it listens gets
/// no answer at all — the caller waits out its timeout.
pub fn serving<I: Interface>(builder: connection::Builder<'_>, path: &'static str, object: I) -> zbus::Result<Connection> {
    builder.method_timeout(TIMEOUT).serve_at(path, object)?.build()
}

/// Match rules in use and how many times each.
#[derive(Debug, Default)]
pub struct Rules {
    counts: HashMap<String, usize>,
}

impl Rules {
    /// One more user of `rule`; true when it is the first (the bus must
    /// be told).
    pub fn take(&mut self, rule: &str) -> bool {
        let n = self.counts.entry(rule.to_owned()).or_default();
        *n += 1;
        *n == 1
    }

    /// One user less; true when it was the last.
    pub fn release(&mut self, rule: &str) -> bool {
        match self.counts.get_mut(rule) {
            Some(n) if *n > 1 => {
                *n -= 1;
                false
            }
            Some(_) => {
                self.counts.remove(rule);
                true
            }
            None => false,
        }
    }
}

/// The connection and its match rules.
pub struct Bus {
    pub conn: Connection,
    rules: Rules,
}

impl Bus {
    pub fn new(conn: Connection) -> Self {
        Self { conn, rules: Rules::default() }
    }

    /// Calls `method` on `dest`; the reply, or the error as text.
    pub fn call<B>(&self, dest: &str, path: &str, iface: &str, method: &str, body: &B) -> Result<Message, String>
    where
        B: serde::Serialize + DynamicType,
    {
        self.conn.call_method(Some(dest), path, Some(iface), method, body).map_err(|e| e.to_string())
    }

    /// The process of connection `owner` (a unique name).
    pub fn pid(&self, owner: &str) -> Result<u32, String> {
        let reply = self.call(DBUS, DBUS_PATH, DBUS, "GetConnectionUnixProcessID", &(owner,))?;
        reply.body().deserialize::<u32>().map_err(|e| e.to_string())
    }

    /// Who owns `name` now (a unique name is its own owner).
    pub fn owner(&self, name: &str) -> Result<String, String> {
        if name.starts_with(':') {
            return Ok(name.to_owned());
        }
        let reply = self.call(DBUS, DBUS_PATH, DBUS, "GetNameOwner", &(name,))?;
        reply.body().deserialize::<String>().map_err(|e| e.to_string())
    }

    pub fn has_owner(&self, name: &str) -> bool {
        self.call(DBUS, DBUS_PATH, DBUS, "NameHasOwner", &(name,)).ok().and_then(|r| r.body().deserialize::<bool>().ok()).unwrap_or(false)
    }

    /// Signals matching `rule` start coming.
    pub fn add_match(&mut self, rule: &str) {
        if self.rules.take(rule) {
            if let Err(err) = self.call(DBUS, DBUS_PATH, DBUS, "AddMatch", &(rule,)) {
                tracing::warn!(rule, %err, "cannot add a match rule");
            }
        }
    }

    /// Signals matching `rule` stop, once nothing else wants them.
    pub fn remove_match(&mut self, rule: &str) {
        if self.rules.release(rule) {
            if let Err(err) = self.call(DBUS, DBUS_PATH, DBUS, "RemoveMatch", &(rule,)) {
                tracing::debug!(rule, %err, "cannot remove a match rule");
            }
        }
    }

    /// Emits a signal of this service's object `path`.
    pub fn emit<B>(&self, path: &str, iface: &str, member: &str, body: &B)
    where
        B: serde::Serialize + DynamicType,
    {
        if let Err(err) = self.conn.emit_signal(None::<&str>, path, iface, member, body) {
            tracing::warn!(member, %err, "cannot emit a signal");
        }
    }
}

/// Signals of an item's object.
pub fn item_rule(owner: &str, path: &str) -> String {
    format!("type='signal',sender='{owner}',path='{path}',interface='org.kde.StatusNotifierItem'")
}

/// Signals of a menu's object.
pub fn menu_rule(owner: &str, path: &str) -> String {
    format!("type='signal',sender='{owner}',path='{path}',interface='com.canonical.dbusmenu'")
}

/// `name` changing hands.
pub fn owner_rule(name: &str) -> String {
    format!("type='signal',sender='{DBUS}',path='{DBUS_PATH}',interface='{DBUS}',member='NameOwnerChanged',arg0='{name}'")
}

/// Signals of the watcher owning `name`.
pub fn watcher_rule(name: &str) -> String {
    format!("type='signal',sender='{name}',interface='{name}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_shared_and_counted() {
        let mut rules = Rules::default();
        assert!(rules.take("a"));
        assert!(!rules.take("a"), "the second user shares it");
        assert!(!rules.release("a"));
        assert!(rules.release("a"), "the last user removes it");
        assert!(!rules.release("a"), "a rule not taken is not removed");
    }

    #[test]
    fn rules_read_as_the_bus_wants_them() {
        assert_eq!(item_rule(":1.5", "/StatusNotifierItem"), "type='signal',sender=':1.5',path='/StatusNotifierItem',interface='org.kde.StatusNotifierItem'");
        assert_eq!(
            owner_rule(":1.5"),
            "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0=':1.5'"
        );
        for rule in [item_rule(":1.5", "/a"), menu_rule(":1.5", "/MenuBar"), owner_rule("org.kde.StatusNotifierWatcher"), watcher_rule("org.kde.StatusNotifierWatcher")] {
            assert!(zbus::MatchRule::try_from(rule.as_str()).is_ok(), "{rule}");
        }
    }
}
