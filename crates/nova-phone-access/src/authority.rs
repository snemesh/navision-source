// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client of the root authority `nova-phone-authd` (`org.novaos.Phone1` on the system bus): one connection and its
//! calls, with the authority's errors told apart ([`Error`]). Only the owner's uid may call (the authority checks).
//! Every call blocks — `Reveal` and `Declare` until the person at the computer answers — so callers keep it off any
//! drawing thread: Settings on its worker, `nova-agentd` on the phone threads.
use nova_phone_feed::{bus, Message, Snapshot};
use zbus::blocking::{Connection, Proxy};

/// Why a call did not answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No authority on the system bus (not installed or not running), or no system bus at all.
    Missing(String),
    /// The authority's own answers: `org.novaos.Phone1.Error.{Refused,NotAllowed,Busy,Failed}` with its reason.
    Refused(String),
    NotAllowed(String),
    Busy(String),
    Failed(String),
    /// Anything else (a bus error, an answer that does not read).
    Other(String),
    /// `Offer` with no declaration of this computer's working keys in force: nothing can be offered under none.
    /// The agents' service declares them when it brings phone access up.
    NoDeclaration(String),
    /// `Declare` the person did not allow in the protected window (said no, closed it, or nobody could be asked).
    Declined(String),
    /// `Offer` while as many pairings as the authority holds at once are under way: a new code comes once one of
    /// them ends ([`Error::offers_wait`]).
    TooManyOffers(String),
}

/// The authority's own words for the refusals this client tells apart. The authority is installed apart from the
/// release (`scripts/install-phone`, as root), so the words of the installed one are the contract: they are read
/// here and nowhere else, and `scripts/check-phone-access` holds the real binary to them.
mod reason {
    /// `Offer`: the offer cannot name a declaration (`nova_phone::trust::Offer::encode`; its other fields — the
    /// root key, the fresh id, the expiry — are never empty).
    pub const NO_DECLARATION: &str = "typed semantics";
    /// `Declare`: the answer to the question was «no».
    pub const DECLINED: &str = "refused by the person";
}

/// `e` with the refusal worded `reason` told apart as `typed`.
fn told(e: Error, reason: &str, typed: fn(String) -> Error) -> Error {
    match e {
        Error::Refused(why) if why == reason => typed(why),
        e => e,
    }
}

impl Error {
    /// The authority's reason, or the bus's text.
    pub fn reason(&self) -> &str {
        match self {
            Self::Missing(t) | Self::Refused(t) | Self::NotAllowed(t) | Self::Busy(t) | Self::Failed(t) | Self::Other(t) | Self::NoDeclaration(t)
            | Self::Declined(t) | Self::TooManyOffers(t) => t,
        }
    }

    /// Of [`Error::TooManyOffers`]: the seconds until a new code can be made, when the authority says them (one
    /// installed before 2026-11-26 does not: there an unused code holds its place for its whole life, `OFFER_SECONDS`).
    pub fn offers_wait(&self) -> Option<u64> {
        match self {
            Self::TooManyOffers(why) => bus::offers::wait(why).flatten(),
            _ => None,
        }
    }
}

/// `Offer`'s refusals told apart.
fn no_offer(e: Error) -> Error {
    match told(e, reason::NO_DECLARATION, Error::NoDeclaration) {
        Error::Refused(why) if bus::offers::wait(&why).is_some() => Error::TooManyOffers(why),
        e => e,
    }
}

/// `projects` as the authority takes them: in order, each once. They are a set — the page lists them as the agents'
/// service's catalogue does, in the order of its file — and out of order the authority answers «projects not
/// valid» (#1883).
fn in_order(projects: &[String]) -> Vec<String> {
    projects.iter().cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect()
}

/// D-Bus's own errors that mean nobody owns the authority's name.
const ABSENT: [&str; 3] = ["org.freedesktop.DBus.Error.ServiceUnknown", "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.UnknownObject"];

fn of(e: zbus::Error) -> Error {
    match e {
        zbus::Error::MethodError(name, text, _) => {
            let (name, text) = (name.as_str().to_owned(), text.unwrap_or_default());
            let own = name.strip_prefix(bus::INTERFACE).and_then(|n| n.strip_prefix(".Error."));
            match own {
                Some("Refused") => Error::Refused(text),
                Some("NotAllowed") => Error::NotAllowed(text),
                Some("Busy") => Error::Busy(text),
                Some("Failed") => Error::Failed(text),
                _ if ABSENT.contains(&name.as_str()) => Error::Missing(text),
                _ => Error::Other(format!("{name}: {text}")),
            }
        }
        zbus::Error::InputOutput(e) => Error::Missing(e.to_string()),
        other => Error::Other(other.to_string()),
    }
}

/// One connection to the system bus and the authority on it.
pub struct Authority { conn: Connection }

impl Authority {
    /// Connects to the system bus; the authority itself is asked only by a call.
    pub fn system() -> Result<Self, Error> { Connection::system().map(|conn| Self { conn }).map_err(of) }

    /// Connects to the bus at `address` (a private `dbus-daemon` of a test whose authority serves `--session`).
    pub fn at(address: &str) -> Result<Self, Error> {
        zbus::blocking::connection::Builder::address(address).and_then(|b| b.build()).map(|conn| Self { conn }).map_err(of)
    }

    /// The connection, for a subscriber of the authority's signals.
    pub fn connection(&self) -> &Connection { &self.conn }

    /// One method call with its body; the answer read as `R`.
    pub fn call<B, R>(&self, method: &str, body: &B) -> Result<R, Error>
    where B: serde::Serialize + zbus::zvariant::DynamicType, R: serde::de::DeserializeOwned + zbus::zvariant::Type {
        let proxy = Proxy::new(&self.conn, bus::NAME, bus::PATH, bus::INTERFACE).map_err(of)?;
        proxy.call(method, body).map_err(of)
    }

    /// A one-use offer for the pairing QR (encoded `trust::Offer`) granting `projects` (their ids), `say` and `decide`.
    /// [`Error::NoDeclaration`]: the owner's keys are not declared yet. [`Error::TooManyOffers`]: wait for a pairing
    /// under way to end. The new code takes the place of an earlier one no phone answered.
    pub fn offer(&self, projects: &[String], say: bool, decide: bool) -> Result<Vec<u8>, Error> {
        self.call("Offer", &(in_order(projects), say, decide)).map_err(no_offer)
    }

    /// New working keys of the owner (TLS SPKI digest and response key) for application profile `application`: the
    /// signed declaration, in force. Asks the person at the computer — blocks until answered; their «no» is
    /// [`Error::Declined`].
    pub fn declare(&self, application: u16, transport: &[u8], response: &[u8]) -> Result<Vec<u8>, Error> {
        self.call("Declare", &(application, transport.to_vec(), response.to_vec())).map_err(|e| told(e, reason::DECLINED, Error::Declined))
    }

    /// Revokes `device`'s registration: the registry's new generation.
    pub fn revoke(&self, device: &[u8]) -> Result<u64, Error> { self.call("Revoke", &(device.to_vec(),)) }

    /// The feed's whole snapshot as the authority writes it (JSON).
    pub fn snapshot_text(&self) -> Result<String, Error> { self.call("Snapshot", &()) }

    /// The snapshot read: the active registrations among it.
    pub fn snapshot(&self) -> Result<Snapshot, Error> { snapshot_of(&self.snapshot_text()?) }
}

/// When an offer stops being taken (Unix seconds), from its encoding; `None` when it does not read.
pub fn expires(offer: &[u8]) -> Option<u64> {
    nova_phone::trust::Offer::decode(offer).ok().map(|o| o.expires)
}

/// A snapshot's text as the authority writes it.
pub fn snapshot_of(text: &str) -> Result<Snapshot, Error> {
    match serde_json::from_str::<Message>(text) {
        Ok(Message::Snapshot(s)) => Ok(s),
        Ok(_) => Err(Error::Other("not a snapshot".into())),
        Err(e) => Err(Error::Other(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method_error(name: &str, text: &str) -> zbus::Error {
        let msg = zbus::message::Message::method_call("/", "Ping").unwrap().build(&()).unwrap();
        zbus::Error::MethodError(zbus::names::OwnedErrorName::try_from(name).unwrap(), Some(text.into()), msg)
    }

    #[test]
    fn the_authoritys_errors_are_told_apart() {
        assert_eq!(of(method_error("org.novaos.Phone1.Error.Refused", "no projects")), Error::Refused("no projects".into()));
        assert_eq!(of(method_error("org.novaos.Phone1.Error.NotAllowed", "uid")), Error::NotAllowed("uid".into()));
        assert_eq!(of(method_error("org.novaos.Phone1.Error.Busy", "x")), Error::Busy("x".into()));
        assert_eq!(of(method_error("org.novaos.Phone1.Error.Failed", "x")), Error::Failed("x".into()));
        assert!(matches!(of(method_error("org.freedesktop.DBus.Error.ServiceUnknown", "x")), Error::Missing(_)));
        assert!(matches!(of(method_error("org.example.Other", "x")), Error::Other(_)));
        assert_eq!(Error::Busy("why".into()).reason(), "why");
    }

    #[test]
    fn only_the_refusal_of_that_reason_is_told_apart() {
        let none = told(Error::Refused(reason::NO_DECLARATION.into()), reason::NO_DECLARATION, Error::NoDeclaration);
        assert_eq!(none, Error::NoDeclaration("typed semantics".into()));
        assert_eq!(none.reason(), "typed semantics", "the authority's words stay for the log");
        let no = told(Error::Refused(reason::DECLINED.into()), reason::DECLINED, Error::Declined);
        assert_eq!(no, Error::Declined("refused by the person".into()));
        let many = Error::Refused("too many offers".into());
        assert_eq!(told(many.clone(), reason::NO_DECLARATION, Error::NoDeclaration), many, "another refusal is itself");
        let busy = Error::Busy(reason::DECLINED.into());
        assert_eq!(told(busy.clone(), reason::DECLINED, Error::Declined), busy, "and so is another kind of answer");
    }

    /// #1887: the authority's «too many offers» is a typed answer with its wait, from an older authority without one.
    #[test]
    fn too_many_offers_is_told_apart_with_its_wait() {
        let full = no_offer(Error::Refused(bus::offers::refusal(137)));
        assert_eq!((&full, full.offers_wait()), (&Error::TooManyOffers("too many offers: free in 137 s".into()), Some(137)));
        let older = no_offer(Error::Refused("too many offers".into()));
        assert_eq!((&older, older.offers_wait()), (&Error::TooManyOffers("too many offers".into()), None));
        assert_eq!(no_offer(Error::Refused("typed semantics".into())), Error::NoDeclaration("typed semantics".into()));
        let other = Error::Refused("projects not valid".into());
        assert_eq!((no_offer(other.clone()), other.offers_wait()), (other, None));
    }

    /// #1883: the projects chosen on the page come in the catalogue's order, the authority wants a sorted set.
    #[test]
    fn the_chosen_projects_go_to_the_authority_in_order_each_once() {
        let chosen = ["p9", "p10", "p2", "p9"].map(String::from);
        assert_eq!(in_order(&chosen), ["p10", "p2", "p9"]);
        assert!(in_order(&[]).is_empty());
    }

    #[test]
    fn a_snapshot_reads_and_anything_else_does_not() {
        let s = Snapshot { generation: 3, declaration: None, registrations: Vec::new(), tombstones: Vec::new() };
        let text = serde_json::to_string(&Message::Snapshot(s.clone())).unwrap();
        assert_eq!(snapshot_of(&text), Ok(s));
        assert!(snapshot_of("{}").is_err());
    }

    #[test]
    fn an_offers_expiry_reads_from_its_encoding() {
        let offer = nova_phone::trust::Offer { root: [1; 32], declaration: [2; 32], offer: [3; 32], expires: 1_800_000_300 };
        assert_eq!(expires(&offer.encode().unwrap()), Some(1_800_000_300));
        assert_eq!(expires(b"junk"), None);
    }
}
