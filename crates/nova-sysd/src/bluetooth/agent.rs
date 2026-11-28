// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's BlueZ agent: the `org.bluez.Agent1` object BlueZ asks while a
//! device pairs — a PIN or passkey to type on a keyboard, a code to
//! confirm — and its registration. The questions show in the pairing
//! ([`Pairs`]); a call that waits for the user only awaits a channel, so
//! BlueZ's `Cancel` and other calls still get through. Only BlueZ may ask,
//! and only about the device NovaOS is pairing — or, while the computer is
//! visible, one that started pairing itself: then even a pairing without a
//! code waits for the user's yes.

use super::pair::{self, Pairs};
use nova_system::{DeviceKind, PairStep};
use std::sync::Arc;
use zbus::{blocking::Connection, message::Header, zvariant::OwnedObjectPath};

/// Where the agent lives on the service's connection.
pub const PATH: &str = "/org/novaos/BluetoothAgent";
/// It shows codes and takes yes or no: keyboards get a code to type.
const CAPABILITY: &str = "KeyboardDisplay";

/// BlueZ's errors for an agent's answer.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

pub struct Agent {
    pairs: Arc<Pairs>,
    /// BlueZ's unique name on the bus: the only caller listened to.
    bluez: String,
}

impl Agent {
    fn check(&self, hdr: &Header<'_>) -> Result<(), AgentError> {
        match hdr.sender() {
            Some(sender) if sender.as_str() == self.bluez => Ok(()),
            _ => Err(AgentError::Rejected("only BlueZ may ask this agent".into())),
        }
    }

    /// The kind of the device NovaOS pairs at `device` (taken in if it
    /// starts pairing while the computer is visible), else a refusal.
    fn ours(&self, device: &OwnedObjectPath) -> Result<DeviceKind, AgentError> {
        let path = device.as_str();
        self.pairs.ours(path).or_else(|| self.pairs.adopt(path)).ok_or_else(|| AgentError::Rejected("NovaOS is not pairing this device".into()))
    }

    /// Asks the user about `code` («» for none) and waits for the answer.
    async fn confirm(&self, device: &OwnedObjectPath, code: String) -> Result<(), AgentError> {
        let answer = self.pairs.ask(device.as_str(), code).ok_or_else(|| AgentError::Rejected("not pairing".into()))?;
        match answer.recv().await {
            Ok(true) => Ok(()),
            Ok(false) => Err(AgentError::Rejected("the user said no".into())),
            Err(_) => Err(AgentError::Canceled("the pairing was let go".into())),
        }
    }

    /// A code typed on the device: shown, and handed to BlueZ.
    fn type_code(&self, device: &OwnedObjectPath) -> String {
        let code = pair::code();
        self.pairs.step(device.as_str(), PairStep::Type { code: code.clone(), typed: 0 });
        code
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {
        tracing::info!("BlueZ released NovaOS's agent");
    }

    async fn request_pin_code(&self, device: OwnedObjectPath, #[zbus(header)] hdr: Header<'_>) -> Result<String, AgentError> {
        self.check(&hdr)?;
        match self.ours(&device)? {
            // An old keyboard takes any PIN typed on it; headsets, speakers,
            // mice, gamepads and sensors without keys know «0000».
            DeviceKind::Keyboard | DeviceKind::Phone | DeviceKind::Computer | DeviceKind::Watch | DeviceKind::Display | DeviceKind::Other => Ok(self.type_code(&device)),
            DeviceKind::Headset | DeviceKind::Speaker | DeviceKind::Mouse | DeviceKind::Gamepad | DeviceKind::Fitness | DeviceKind::Tag => Ok("0000".into()),
        }
    }

    async fn display_pin_code(&self, device: OwnedObjectPath, pincode: String, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        self.ours(&device)?;
        self.pairs.step(device.as_str(), PairStep::Type { code: pincode, typed: 0 });
        Ok(())
    }

    async fn request_passkey(&self, device: OwnedObjectPath, #[zbus(header)] hdr: Header<'_>) -> Result<u32, AgentError> {
        self.check(&hdr)?;
        self.ours(&device)?;
        self.type_code(&device).parse().map_err(|_| AgentError::Rejected("no code".into()))
    }

    async fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, entered: u16, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        self.ours(&device)?;
        let typed = u8::try_from(entered).unwrap_or(u8::MAX);
        self.pairs.step(device.as_str(), PairStep::Type { code: format!("{passkey:06}"), typed });
        Ok(())
    }

    async fn request_confirmation(&self, device: OwnedObjectPath, passkey: u32, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        self.ours(&device)?;
        self.confirm(&device, format!("{passkey:06}")).await
    }

    /// Pairing without a code («just works»): one the computer started
    /// goes on; one the device started waits for the user.
    async fn request_authorization(&self, device: OwnedObjectPath, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        self.ours(&device)?;
        if self.pairs.incoming(device.as_str()) {
            return self.confirm(&device, String::new()).await;
        }
        Ok(())
    }

    async fn authorize_service(&self, device: OwnedObjectPath, uuid: String, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        if self.pairs.known(device.as_str()) {
            Ok(())
        } else {
            tracing::info!(device = device.as_str(), uuid, "a service of an unpaired device refused");
            Err(AgentError::Rejected("not paired".into()))
        }
    }

    async fn cancel(&self, #[zbus(header)] hdr: Header<'_>) -> Result<(), AgentError> {
        self.check(&hdr)?;
        self.pairs.cancelled();
        Ok(())
    }
}

/// Serves the agent on `bus` and makes it BlueZ's default, for the BlueZ
/// owning its name now (`bluez`). Again after BlueZ restarts: the object
/// is replaced, so it listens to the new owner.
pub fn register(bus: &Connection, bluez: &str, pairs: Arc<Pairs>) -> Result<(), String> {
    let server = bus.object_server();
    let _ = server.remove::<Agent, _>(PATH);
    server.at(PATH, Agent { pairs, bluez: bluez.to_owned() }).map_err(|e| e.to_string())?;
    let path = zbus::zvariant::ObjectPath::try_from(PATH).map_err(|e| e.to_string())?;
    const MANAGER: (&str, &str, &str) = ("org.bluez", "/org/bluez", "org.bluez.AgentManager1");
    match crate::dbus::call::<_, ()>(bus, MANAGER.0, MANAGER.1, MANAGER.2, "RegisterAgent", &(&path, CAPABILITY)) {
        // Registered before, on this connection.
        Err(err) if !err.contains("AlreadyExists") => return Err(format!("RegisterAgent: {err}")),
        _ => {}
    }
    crate::dbus::call::<_, ()>(bus, MANAGER.0, MANAGER.1, MANAGER.2, "RequestDefaultAgent", &(&path,)).map_err(|e| format!("RequestDefaultAgent: {e}"))?;
    tracing::info!(path = PATH, "registered as BlueZ's agent");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the BlueZ of this computer: `cargo test -p nova-sysd -- --ignored`.
    #[test]
    #[ignore = "needs BlueZ on the system bus"]
    fn bluez_takes_the_agent_as_its_default() {
        let bus = Connection::system().unwrap();
        let owner = crate::dbus::call::<_, String>(&bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &("org.bluez",)).unwrap();
        register(&bus, &owner, Arc::default()).unwrap();
        register(&bus, &owner, Arc::default()).expect("again, after BlueZ restarted");
        let path = zbus::zvariant::ObjectPath::try_from(PATH).unwrap();
        crate::dbus::call::<_, ()>(&bus, "org.bluez", "/org/bluez", "org.bluez.AgentManager1", "UnregisterAgent", &(&path,)).unwrap();
    }
}
