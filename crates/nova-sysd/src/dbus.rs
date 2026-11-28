// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system bus (and the session bus, for media players), as the sources use it: method calls, properties, and
//! threads that poke a source whenever a service signals something.

use crate::source::Poke;
use std::collections::HashMap;
use zbus::{
    blocking::{Connection, MessageIterator},
    message::Type,
    zvariant::{DynamicType, OwnedValue, Value},
    MatchRule,
};

/// Properties of one interface.
pub type Props = HashMap<String, OwnedValue>;

/// The system bus; sources share one connection.
pub fn system() -> Option<Connection> {
    match Connection::system() {
        Ok(conn) => Some(conn),
        Err(err) => {
            tracing::warn!(%err, "no system bus");
            None
        }
    }
}

/// The session bus: media players are on it.
pub fn session() -> Option<Connection> {
    match Connection::session() {
        Ok(conn) => Some(conn),
        Err(err) => {
            tracing::warn!(%err, "no session bus");
            None
        }
    }
}

/// Calls `method` and reads its reply as `R`.
pub fn call<B, R>(conn: &Connection, dest: &str, path: &str, iface: &str, method: &str, body: &B) -> Result<R, String>
where
    B: serde::Serialize + DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let reply = conn.call_method(Some(dest), path, Some(iface), method, body).map_err(|e| e.to_string())?;
    reply.body().deserialize::<R>().map_err(|e| e.to_string())
}

/// Every property of `iface` on `path`.
pub fn props(conn: &Connection, dest: &str, path: &str, iface: &str) -> Result<Props, String> {
    call(conn, dest, path, "org.freedesktop.DBus.Properties", "GetAll", &(iface,))
}

pub fn set_prop<'v>(conn: &Connection, dest: &str, path: &str, iface: &str, name: &str, value: impl Into<Value<'v>>) -> Result<(), String> {
    let value: Value<'v> = value.into();
    call::<_, ()>(conn, dest, path, "org.freedesktop.DBus.Properties", "Set", &(iface, name, value))
}

/// Takes property `key` as a `T`.
pub fn take<T: TryFrom<OwnedValue>>(props: &mut Props, key: &str) -> Option<T> {
    props.remove(key).and_then(|v| T::try_from(v).ok())
}

/// A service owns `name` on the bus now.
pub fn has_owner(conn: &Connection, name: &str) -> bool {
    call::<_, bool>(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", &(name,))
        .unwrap_or(false)
}

/// Pokes on every signal from objects under `namespace`, and when `service`
/// comes or goes, each rule on a thread of its own, until the source is gone.
pub fn watch(conn: &Connection, service: &'static str, namespace: &'static str, poke: &Poke) {
    let rules = || -> zbus::Result<[MatchRule<'static>; 2]> {
        Ok([
            MatchRule::builder().msg_type(Type::Signal).path_namespace(namespace)?.build(),
            MatchRule::builder()
                .msg_type(Type::Signal)
                .sender("org.freedesktop.DBus")?
                .interface("org.freedesktop.DBus")?
                .member("NameOwnerChanged")?
                .arg(0, service)?
                .build(),
        ])
    };
    let rules = match rules() {
        Ok(rules) => rules,
        Err(err) => {
            tracing::warn!(%err, service, "cannot watch");
            return;
        }
    };
    for rule in rules {
        watch_rule(conn, rule, poke.clone(), service);
    }
}

/// Pokes on every message matching `rule`, from a thread of its own.
pub fn watch_rule(conn: &Connection, rule: MatchRule<'static>, poke: Poke, what: &'static str) {
    let messages = match MessageIterator::for_match_rule(rule, conn, Some(64)) {
        Ok(messages) => messages,
        Err(err) => {
            tracing::warn!(%err, what, "cannot watch");
            return;
        }
    };
    let spawned = std::thread::Builder::new().name(format!("watch {what}")).spawn(move || {
        for message in messages {
            if message.is_err() || !poke.poke() {
                break;
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, what, "cannot watch");
    }
}
