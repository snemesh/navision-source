// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent on the system bus: the `AuthenticationAgent` object at
//! [`PATH`] ([`object`]) and its registration with polkitd's Authority
//! for a subject ([`subject`]), undone when the [`Registration`] goes.
//! polkitd allows one agent per session: when another one is there,
//! registering fails with [`RegisterError::Taken`] and NovaOS's agent
//! steps aside. A restarted polkitd forgets the agent: [`watch`] trusts
//! its new name and registers again.

pub mod object;
pub mod subject;
pub mod watch;

use crate::driver::Input;
use object::{AgentObject, Trusted};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};
pub use subject::Subject;
use zbus::blocking::{fdo::DBusProxy, Connection};

/// Where the agent object lives on the agent's connection.
pub const PATH: &str = "/org/novaos/PolkitAgent";

/// polkitd's well-known name on the system bus.
pub const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    /// No system bus, or no polkitd on it.
    Unavailable(String),
    /// Another agent already serves this subject.
    Taken(String),
    /// polkitd said no (the agent is not in that session, say).
    Refused(String),
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegisterError::Unavailable(e) => write!(f, "polkit is not available: {e}"),
            RegisterError::Taken(e) => write!(f, "another authentication agent serves this session: {e}"),
            RegisterError::Refused(e) => write!(f, "polkit refused the agent: {e}"),
        }
    }
}

impl std::error::Error for RegisterError {}

/// The system bus.
pub fn system() -> Result<Connection, RegisterError> {
    Connection::system().map_err(|e| RegisterError::Unavailable(e.to_string()))
}

/// The agent registered with polkitd; unregistered when dropped.
pub struct Registration {
    conn: Connection,
    subject: Subject,
    /// Registered and not yet unregistered; the watcher registers again
    /// with a restarted polkitd only while this holds.
    active: Arc<AtomicBool>,
}

impl Registration {
    /// Serves the agent object on `conn` and registers it for `subject`;
    /// requests go to the agent's thread through `to_driver`. `locale`
    /// is the language polkitd translates action messages into. From then
    /// on a thread follows polkitd's restarts ([`watch`]).
    pub fn register(conn: Connection, subject: Subject, locale: &str, to_driver: Sender<Input>) -> Result<Self, RegisterError> {
        let unavailable = |e: zbus::Error| RegisterError::Unavailable(e.to_string());
        // Subscribed first: a restart right after polkitd's name is read is still heard.
        let changes = DBusProxy::new(&conn).and_then(|bus| bus.receive_name_owner_changed_with_args(&[(0, AUTHORITY)])).map_err(unavailable)?;
        let owner = authority_owner(&conn)?;
        let trusted = Arc::new(Trusted::new(Some(owner.clone())));
        conn.object_server().at(PATH, AgentObject::new(to_driver.clone(), trusted.clone())).map_err(unavailable)?;
        register_with(&conn, &subject, locale)?;
        tracing::info!(?subject, path = PATH, "registered as the polkit authentication agent");
        let active = Arc::new(AtomicBool::new(true));
        let register = {
            let (subject, locale) = (subject.clone(), locale.to_owned());
            Box::new(move |conn: &Connection| register_with(conn, &subject, &locale))
        };
        let watcher = watch::Watcher {
            conn: conn.clone(),
            changes,
            watch: watch::Watch::new(Some(owner)),
            trusted,
            to_driver,
            register,
            active: active.clone(),
        };
        watch::spawn(watcher).map_err(|e| RegisterError::Unavailable(e.to_string()))?;
        Ok(Self { conn, subject, active })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Tells polkitd the agent is gone (also on drop). polkitd forgets an
    /// agent whose bus connection closes anyway; this is the polite way.
    pub fn unregister(&mut self) {
        if !self.active.swap(false, Ordering::SeqCst) {
            return;
        }
        let call = self.conn.call_method(Some(AUTHORITY), AUTHORITY_PATH, Some(AUTHORITY_IFACE), "UnregisterAuthenticationAgent", &(self.subject.wire(), PATH));
        match call {
            Ok(_) => tracing::info!("unregistered the polkit authentication agent"),
            Err(err) => tracing::warn!(%err, "cannot unregister the polkit authentication agent"),
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.unregister();
    }
}

/// `RegisterAuthenticationAgent` with whoever owns polkitd's name now.
fn register_with(conn: &Connection, subject: &Subject, locale: &str) -> Result<(), RegisterError> {
    let call = conn.call_method(Some(AUTHORITY), AUTHORITY_PATH, Some(AUTHORITY_IFACE), "RegisterAuthenticationAgent", &(subject.wire(), locale, PATH));
    match call {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, msg, _)) => {
            let msg = msg.unwrap_or_default();
            if msg.contains("already exists") {
                Err(RegisterError::Taken(msg))
            } else {
                Err(RegisterError::Refused(format!("{name}: {msg}")))
            }
        }
        Err(e) => Err(RegisterError::Unavailable(e.to_string())),
    }
}

/// polkitd's unique bus name, starting it if the bus has not yet.
fn authority_owner(conn: &Connection) -> Result<String, RegisterError> {
    const DBUS: (&str, &str, &str) = ("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus");
    let _ = conn.call_method(Some(DBUS.0), DBUS.1, Some(DBUS.2), "StartServiceByName", &(AUTHORITY, 0u32));
    let reply = conn
        .call_method(Some(DBUS.0), DBUS.1, Some(DBUS.2), "GetNameOwner", &(AUTHORITY,))
        .map_err(|e| RegisterError::Unavailable(format!("no polkitd on the system bus: {e}")))?;
    reply.body().deserialize::<String>().map_err(|e| RegisterError::Unavailable(e.to_string()))
}
