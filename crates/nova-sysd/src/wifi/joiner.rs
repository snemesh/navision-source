// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Searching and joining, which take root: the [`Joiner`] trait the Wi‑Fi
//! source asks, and its adapter [`Wifid`] that calls `nova-wifid` on the
//! system bus (`nova_wifi`). Without the service installed nothing is
//! joined here, and the shell hands joining to Помощник.

use nova_system::Passphrase;
use nova_wifi::{Found, Refusal};
use std::time::Duration;
use zbus::blocking::Connection;

/// A join takes up to about 70 s: a search, associating, the password, an
/// address, and the way back when it fails (each step is bounded inside
/// `nova-wifid`); polkit may ask on top. Past this the service is taken for
/// hung, and the user is told the join may still end on its own.
const JOIN_TIMEOUT: Duration = Duration::from_secs(120);

/// What searches for networks and joins them.
pub trait Joiner: Send {
    /// It can be asked now (the service is installed).
    fn available(&self) -> bool;

    /// Searches, and tells what it found once the search is over; may block for seconds.
    fn scan(&self) -> Result<Vec<Found>, String>;

    /// Joins `ssid` and answers once the computer is on it; may block for a minute.
    fn join(&self, ssid: &str, password: Option<&Passphrase>, hidden: bool) -> Result<(), (Refusal, String)>;

    /// Forgets a network NovaOS saved.
    fn forget(&self, ssid: &str) -> Result<(), String>;
}

/// `nova-wifid` over the system bus; D-Bus starts it when called.
pub struct Wifid {
    bus: Option<Connection>,
}

impl Wifid {
    pub fn new() -> Self {
        let bus = zbus::blocking::connection::Builder::system().map(|b| b.method_timeout(JOIN_TIMEOUT)).and_then(|b| b.build());
        Self { bus: bus.map_err(|err| tracing::warn!(%err, "no system bus for nova-wifid")).ok() }
    }

    fn call<B, R>(&self, method: &str, body: &B) -> Result<R, zbus::Error>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let bus = self.bus.as_ref().ok_or(zbus::Error::Unsupported)?;
        let call = || bus.call_method(Some(nova_wifi::BUS_NAME), nova_wifi::PATH, Some(nova_wifi::INTERFACE), method, body);
        // The service may just be going away idle as the call lands: once more starts it anew.
        let reply = match call() {
            Err(zbus::Error::MethodError(name, ..)) if gone(name.as_str()) => call()?,
            other => other?,
        };
        reply.body().deserialize::<R>()
    }
}

/// The bus found no service to take the call.
fn gone(error: &str) -> bool {
    matches!(error, "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NameHasNoOwner")
}

/// The refusal behind a failed call, and its words for the user.
fn refusal(err: zbus::Error) -> (Refusal, String) {
    match err {
        zbus::Error::MethodError(name, detail, _) => {
            let r = Refusal::from_error_name(name.as_str());
            let words = detail.filter(|d| !d.is_empty() && name.as_str().starts_with(nova_wifi::ERROR_PREFIX)).unwrap_or_else(|| r.words().to_owned());
            (r, words)
        }
        zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => {
            (Refusal::Timeout, format!("nova-wifid не ответил за {} с; подключение могло ещё закончиться само — посмотрите состояние Wi‑Fi", JOIN_TIMEOUT.as_secs()))
        }
        other => (Refusal::Failed, other.to_string()),
    }
}

impl Joiner for Wifid {
    fn available(&self) -> bool {
        let Some(bus) = &self.bus else { return false };
        crate::dbus::call::<_, Vec<String>>(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListActivatableNames", &())
            .is_ok_and(|names| names.iter().any(|n| n == nova_wifi::BUS_NAME))
    }

    fn scan(&self) -> Result<Vec<Found>, String> {
        let text: String = self.call("Scan", &()).map_err(|e| refusal(e).1)?;
        nova_wifi::decode_found(&text)
    }

    fn join(&self, ssid: &str, password: Option<&Passphrase>, hidden: bool) -> Result<(), (Refusal, String)> {
        self.call::<_, ()>("Join", &(ssid, password.map_or("", Passphrase::expose), hidden)).map_err(refusal)
    }

    fn forget(&self, ssid: &str) -> Result<(), String> {
        self.call::<_, ()>("Forget", &(ssid,)).map_err(|e| refusal(e).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_s_words_reach_the_user_and_a_foreign_error_s_do_not() {
        let ours = zbus::names::OwnedErrorName::try_from(Refusal::WrongPassword.error_name()).unwrap();
        let msg = zbus::message::Message::method_call("/", "Ping").unwrap().build(&()).unwrap();
        let (r, words) = refusal(zbus::Error::MethodError(ours, Some("Сеть «Дом» не приняла пароль".into()), msg.clone()));
        assert_eq!((r, words.as_str()), (Refusal::WrongPassword, "Сеть «Дом» не приняла пароль"));
        let foreign = zbus::names::OwnedErrorName::try_from("org.freedesktop.DBus.Error.ServiceUnknown").unwrap();
        let (r, words) = refusal(zbus::Error::MethodError(foreign, Some("The name is not activatable".into()), msg));
        assert_eq!((r, words.as_str()), (Refusal::Failed, "Не удалось подключиться"));
        let (r, words) = refusal(zbus::Error::InputOutput(std::sync::Arc::new(std::io::ErrorKind::TimedOut.into())));
        assert_eq!(r, Refusal::Timeout);
        assert!(words.contains("120 с"), "{words}");
    }
}
