// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.freedesktop.PolicyKit1.AuthenticationAgent` object polkitd
//! calls. A call only hands the request to the agent's thread and awaits
//! its outcome: zbus runs each call as a task of its own, so a dialog that
//! stays open never holds up `CancelAuthentication` or other requests.
//! Only polkitd itself may call ([`Trusted`]): anyone on the system bus
//! could otherwise make the agent show a dialog of their choosing.

use crate::{
    driver::Input,
    flow::Outcome,
    request::{Identity, Request},
};
use std::{
    collections::HashMap,
    sync::{mpsc::Sender, Arc, Mutex, RwLock},
};
use zbus::{message::Header, zvariant::OwnedValue};

/// polkit's errors for an agent's answer.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub(crate) enum PolkitError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
    NotAuthorized(String),
}

/// polkitd's unique name on the bus, the only caller listened to; none
/// while polkitd is away. A restarted polkitd has a new name, and the
/// watcher ([`super::watch`]) puts it here.
#[derive(Debug, Default)]
pub struct Trusted(RwLock<Option<String>>);

impl Trusted {
    pub fn new(name: Option<String>) -> Self {
        Self(RwLock::new(name))
    }

    pub fn set(&self, name: Option<String>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = name;
    }

    /// Whether `sender` is polkitd.
    pub fn is(&self, sender: &str) -> bool {
        self.0.read().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(sender)
    }
}

/// The agent object.
pub(crate) struct AgentObject {
    /// The agent's thread. A `Mutex` only because `Sender` is not `Sync`;
    /// sends never wait.
    to_driver: Mutex<Sender<Input>>,
    authority: Arc<Trusted>,
}

impl AgentObject {
    pub fn new(to_driver: Sender<Input>, authority: Arc<Trusted>) -> Self {
        Self { to_driver: Mutex::new(to_driver), authority }
    }

    fn check_caller(&self, hdr: &Header<'_>) -> Result<(), PolkitError> {
        match hdr.sender() {
            Some(sender) if self.authority.is(sender.as_str()) => Ok(()),
            other => {
                tracing::warn!(sender = ?other.map(|s| s.as_str().to_owned()), "an authentication request not from polkitd, refused");
                Err(PolkitError::NotAuthorized("only polkitd may ask this agent".into()))
            }
        }
    }

    fn send(&self, input: Input) -> Result<(), PolkitError> {
        let to = self.to_driver.lock().map_err(|_| PolkitError::Failed("agent thread gone".into()))?;
        to.send(input).map_err(|_| PolkitError::Failed("agent thread gone".into()))
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AgentObject {
    #[allow(clippy::too_many_arguments)] // the D-Bus method's arguments are the interface's
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
        #[zbus(header)] hdr: Header<'_>,
    ) -> Result<(), PolkitError> {
        self.check_caller(&hdr)?;
        let req = Request {
            action_id,
            message,
            icon_name,
            details: details.into_iter().collect(),
            cookie,
            identities: identities.iter().map(|(kind, d)| identity(kind, d)).collect(),
        };
        let (reply, outcome) = async_channel::bounded(1);
        self.send(Input::Begin(req, reply))?;
        match outcome.recv().await {
            Ok(Outcome::Allowed) => Ok(()),
            Ok(Outcome::Cancelled) => Err(PolkitError::Cancelled("Authentication dialog was dismissed by the user".into())),
            Ok(Outcome::Failed(why)) => Err(PolkitError::Failed(why)),
            Err(_) => Err(PolkitError::Cancelled("the agent stopped".into())),
        }
    }

    async fn cancel_authentication(&self, cookie: String, #[zbus(header)] hdr: Header<'_>) -> Result<(), PolkitError> {
        self.check_caller(&hdr)?;
        self.send(Input::Cancel(cookie))
    }
}

/// A polkit identity: `("unix-user", {"uid": u})`, `("unix-group", {"gid": u})`.
fn identity(kind: &str, details: &HashMap<String, OwnedValue>) -> Identity {
    let id = |key: &str| details.get(key).and_then(|v| u32::try_from(v).ok());
    match (kind, id("uid"), id("gid")) {
        ("unix-user", Some(uid), _) => Identity::User(uid),
        ("unix-group", _, Some(gid)) => Identity::Group(gid),
        _ => Identity::Other(kind.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn dict(key: &str, v: u32) -> HashMap<String, OwnedValue> {
        HashMap::from([(key.to_string(), OwnedValue::try_from(Value::U32(v)).unwrap())])
    }

    #[test]
    fn only_the_current_polkitd_is_trusted() {
        let t = Trusted::new(Some(":1.5".into()));
        assert!(t.is(":1.5"));
        assert!(!t.is(":1.6"));
        t.set(None);
        assert!(!t.is(":1.5"), "polkitd is away: nobody");
        assert!(!t.is(""));
        t.set(Some(":1.9".into()));
        assert!(t.is(":1.9") && !t.is(":1.5"), "the restarted polkitd, not the old one");
    }

    #[test]
    fn identities_from_the_wire() {
        assert_eq!(identity("unix-user", &dict("uid", 1000)), Identity::User(1000));
        assert_eq!(identity("unix-group", &dict("gid", 27)), Identity::Group(27));
        assert_eq!(identity("unix-netgroup", &HashMap::new()), Identity::Other("unix-netgroup".into()));
        assert_eq!(identity("unix-user", &HashMap::new()), Identity::Other("unix-user".into()), "no uid");
    }
}
