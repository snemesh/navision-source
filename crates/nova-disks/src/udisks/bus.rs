// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system bus as the adapter uses it: connecting, calls, and threads
//! that wake the service whenever udisks2 signals something.

use crate::op::OpError;
use crate::source::Wake;
use zbus::{
    blocking::{Connection, MessageIterator},
    message::Type,
    zvariant::DynamicType,
    MatchRule,
};

pub const DEST: &str = "org.freedesktop.UDisks2";
pub const ROOT: &str = "/org/freedesktop/UDisks2";
pub const MANAGER: &str = "/org/freedesktop/UDisks2/Manager";

/// The system bus, with no method timeout on purpose: zbus sets none unless
/// `Builder::method_timeout` asks (5.19, `connection/builder.rs`), so a
/// `Block.Format` with `erase`, a `Filesystem.Resize` or `Repair` of a big
/// disk is waited for as long as udisks works on it — what libudisks2 does
/// for GNOME Disks (`g_dbus_proxy_set_default_timeout (proxy, G_MAXINT)` in
/// `init_interface_proxy`, udisksclient.c). Never replace this with a builder
/// that sets one: a cut-off reply leaves udisks working with nobody to tell.
pub fn system() -> Result<Connection, OpError> {
    Connection::system().map_err(|e| OpError::Unavailable(e.to_string()))
}

/// Calls `method` on udisks2 and reads its reply as `R`.
pub fn call<B, R>(conn: &Connection, path: &str, iface: &str, method: &str, body: &B) -> Result<R, zbus::Error>
where
    B: serde::Serialize + DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let reply = conn.call_method(Some(DEST), path, Some(iface), method, body)?;
    reply.body().deserialize::<R>()
}

/// Wakes on every signal from objects under the udisks2 root, and when the
/// service comes or goes; each rule on a thread of its own, until the wake
/// says the service is gone.
pub fn watch(conn: &Connection, wake: &Wake) {
    let rules = || -> zbus::Result<[MatchRule<'static>; 2]> {
        Ok([
            MatchRule::builder().msg_type(Type::Signal).path_namespace(ROOT)?.build(),
            MatchRule::builder()
                .msg_type(Type::Signal)
                .sender("org.freedesktop.DBus")?
                .interface("org.freedesktop.DBus")?
                .member("NameOwnerChanged")?
                .arg(0, DEST)?
                .build(),
        ])
    };
    let rules = match rules() {
        Ok(rules) => rules,
        Err(err) => {
            tracing::warn!(%err, "cannot watch udisks2");
            return;
        }
    };
    for (n, rule) in rules.into_iter().enumerate() {
        let messages = match MessageIterator::for_match_rule(rule, conn, Some(64)) {
            Ok(messages) => messages,
            Err(err) => {
                tracing::warn!(%err, "cannot watch udisks2");
                continue;
            }
        };
        let wake = wake.clone();
        let spawned = std::thread::Builder::new().name(format!("watch udisks2 {n}")).spawn(move || {
            for message in messages {
                if message.is_err() || !wake() {
                    break;
                }
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot watch udisks2");
        }
    }
}
