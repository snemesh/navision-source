// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's thin D-Bus adapter to the root authority `nova-phone-authd` (`org.novaos.Phone1` on the system bus,
//! docs/phone/b2-authd-adapters.md): the pairing calls behind `pair::Authority`, the declaration of the owner's working
//! keys, and the registry feed (D-C) — subscribe, one snapshot, then `Since` on every `Changed`, each applied through
//! the owner's `Cutoff` and acknowledged after. The feed thread sleeps on the bus: it wakes for a `Changed` signal or
//! for the authority's name changing hands (lost → `Event::Lost`, a new owner → a fresh snapshot). Nothing polls.
use super::{feed::{Change, Event}, pair::{Authority, Refused}, ports::Registration};
use nova_phone::app::{Binding, Id, PublicKey, Role};
use nova_phone_access::authority::{self, Authority as Client};
use nova_phone_feed::{bus, Message};
use zbus::{blocking::MessageIterator, message::Type};

/// The reason the authority gives for a reveal of an offer it already answered (`Pairings::reveal`).
const ALREADY_ANSWERED: &str = "already answered";

/// The shared client (`nova_phone_access::authority`) seen through the owner's `Refused`.
pub(crate) struct Bus { client: Client }

fn refused(e: authority::Error) -> Refused {
    match e {
        authority::Error::Missing(_) | authority::Error::Other(_) => Refused::Other(format!("{e:?}")),
        e if e.reason() == ALREADY_ANSWERED => Refused::Answered,
        e => Refused::Other(format!("{e:?}")),
    }
}

fn other(e: impl std::fmt::Display) -> Refused { Refused::Other(e.to_string()) }

impl Bus {
    #[cfg(feature = "phone-owner")]
    pub fn system() -> Result<Self, authority::Error> { Ok(Self { client: Client::system()? }) }
    /// The same authority on the bus at `address` (the composed pairing test's private bus).
    #[cfg(test)]
    pub fn at(address: &str) -> Result<Self, authority::Error> { Ok(Self { client: Client::at(address)? }) }

    fn call<B: serde::Serialize + zbus::zvariant::DynamicType, R: serde::de::DeserializeOwned + zbus::zvariant::Type>(&self, method: &str, body: &B)
        -> Result<R, Refused> {
        self.client.call(method, body).map_err(refused)
    }

    /// New working keys for the declaration: asks the person at the computer (polkit) — blocks until answered.
    /// The person's «no» is the client's `Error::Declined`.
    pub fn declare(&self, application: u16, transport: &Id, response: &[u8]) -> Result<Vec<u8>, authority::Error> {
        self.client.declare(application, transport, response)
    }

    /// A one-use offer for the pairing QR (encoded `trust::Offer`); with no declaration in force, the client's
    /// `Error::NoDeclaration`.
    pub fn offer(&self, projects: &[String], say: bool, decide: bool) -> Result<Vec<u8>, authority::Error> {
        self.client.offer(projects, say, decide)
    }

    #[cfg(feature = "phone-owner")]
    pub fn revoke(&self, device: &[u8]) -> Result<u64, Refused> { self.client.revoke(device).map_err(refused) }

    /// The feed's whole snapshot as the authority writes it (JSON).
    pub fn snapshot_text(&self) -> Result<String, Refused> { self.client.snapshot_text().map_err(refused) }

    pub fn acknowledge(&self, generation: u64) -> Result<(), Refused> { self.call("Acknowledge", &(generation,)) }

    fn snapshot(&self) -> Result<Event, Refused> {
        let s = self.client.snapshot().map_err(refused)?;
        s.check().map_err(other)?;
        // No declaration yet: nothing can be served; the view stays stale (Lost) until one comes.
        let Some(declaration) = s.declaration else { return Ok(Event::Lost) };
        Ok(Event::Snapshot { generation: s.generation, declaration, tombstones: s.tombstones.into_iter().map(binding).collect(),
            registrations: s.registrations.into_iter().map(registration).collect() })
    }

    /// Updates after `generation`; `None` when the authority no longer has them (take a snapshot).
    fn since(&self, generation: u64) -> Result<Option<Vec<Event>>, Refused> {
        let (kept, text): (bool, String) = self.call("Since", &(generation,))?;
        if !kept { return Ok(None); }
        let messages: Vec<Message> = serde_json::from_str(&text).map_err(other)?;
        messages.into_iter().map(|m| match m {
            Message::Update(u) => Ok(Event::Update { generation: u.generation, change: change(u.change) }),
            _ => Err(other("not an update")),
        }).collect::<Result<Vec<_>, _>>().map(Some)
    }
}

impl Authority for Bus {
    fn declaration(&self) -> Result<Vec<u8>, Refused> { self.call("Declaration", &()) }
    fn commit(&self, commit: &[u8]) -> Result<Vec<u8>, Refused> { self.call("Commit", &(commit.to_vec(),)) }
    fn reveal(&self, offer: &Id, intent: &[u8]) -> Result<Vec<u8>, Refused> { self.call("Reveal", &(offer.to_vec(), intent.to_vec())) }
    fn again(&self, offer: &Id, intent: &[u8]) -> Result<Vec<u8>, Refused> { self.call("Again", &(offer.to_vec(), intent.to_vec())) }
    fn confirm(&self, signed: &[u8]) -> Result<u32, Refused> { self.call("Confirm", &(signed.to_vec(),)) }
}

fn binding(b: nova_phone_feed::Binding) -> Binding { Binding { computer: b.computer, device: b.device, epoch: b.epoch } }

/// An active registration as the owner serves it. A decision key that has not proved itself yet is not served.
fn registration(l: nova_phone_feed::Live) -> Registration {
    let decision = if l.decide { l.decision.map(|public| PublicKey { role: Role::Decision, public }) } else { None };
    Registration { binding: binding(l.binding), request: PublicKey { role: Role::Device, public: l.request }, decision, grant: l.grant,
        projects: l.projects, say: l.say, decide: l.decide }
}

fn change(c: nova_phone_feed::Change) -> Change {
    match c {
        nova_phone_feed::Change::Live(l) => Change::Live(registration(l)),
        nova_phone_feed::Change::Tombstone(b) => Change::Tombstone(binding(b)),
        nova_phone_feed::Change::Declaration(d) => Change::Declaration(d),
    }
}

/// What the feed thread does with each event: the owner's `Cutoff` (true: applied and cut off, so acknowledge).
pub(crate) type Apply = Box<dyn FnMut(Event) -> bool + Send>;

/// The feed thread: one snapshot, then updates on each `Changed`, a fresh snapshot after a gap or when the authority's
/// name gets a new owner; `Lost` while it has none. Ends with the connection.
pub(crate) fn follow(bus: std::sync::Arc<Bus>, mut apply: Apply) -> std::io::Result<std::thread::JoinHandle<()>> {
    let rules = [
        format!("type='signal',sender='{}',interface='{}',member='Changed',path='{}'", bus::NAME, bus::INTERFACE, bus::PATH),
        format!("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{}'", bus::NAME),
    ];
    let dbus = zbus::blocking::fdo::DBusProxy::new(bus.client.connection()).map_err(std::io::Error::other)?;
    for rule in &rules {
        let rule = zbus::MatchRule::try_from(rule.as_str()).map_err(std::io::Error::other)?;
        dbus.add_match_rule(rule).map_err(std::io::Error::other)?;
    }
    let messages = MessageIterator::from(bus.client.connection());
    std::thread::Builder::new().name("nova-phone-feed".into()).spawn(move || {
        let mut at = resync(&bus, &mut apply);
        for message in messages {
            let Ok(message) = message else { break };
            if message.message_type() != Type::Signal { continue; }
            let header = message.header();
            match header.member().map(|m| m.as_str()) {
                Some("NameOwnerChanged") => {
                    let Ok((_, _, owner)) = message.body().deserialize::<(String, String, String)>() else { continue };
                    if owner.is_empty() { apply(Event::Lost); at = None; } else { at = resync(&bus, &mut apply); }
                }
                Some("Changed") => {
                    at = match at {
                        None => resync(&bus, &mut apply),
                        Some(g) => match bus.since(g) {
                            Ok(Some(events)) => {
                                let mut g = Some(g);
                                for event in events {
                                    let generation = match &event { Event::Update { generation, .. } => *generation, _ => 0 };
                                    if !apply(event) { g = None; break; }
                                    let _ = bus.acknowledge(generation);
                                    g = Some(generation);
                                }
                                if g.is_none() { resync(&bus, &mut apply) } else { g }
                            }
                            Ok(None) => resync(&bus, &mut apply),
                            Err(e) => { tracing::warn!("phone feed: since: {e:?}"); apply(Event::Lost); None }
                        },
                    };
                }
                _ => {}
            }
        }
        apply(Event::Lost);
    })
}

/// Subscribe and take a whole snapshot: the generation it is at, or `None` (lost; the next signal tries again).
fn resync(bus: &Bus, apply: &mut Apply) -> Option<u64> {
    if let Err(e) = bus.call::<_, ()>("Subscribe", &()) { tracing::warn!("phone feed: subscribe: {e:?}"); apply(Event::Lost); return None; }
    match bus.snapshot() {
        Ok(event @ Event::Snapshot { generation, .. }) => {
            if !apply(event) { return None; }
            let _ = bus.acknowledge(generation);
            Some(generation)
        }
        Ok(lost) => { apply(lost); None }
        Err(e) => { tracing::warn!("phone feed: snapshot: {e:?}"); apply(Event::Lost); None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_registration_serves_its_decision_key_only_once_it_proved_itself() {
        let b = nova_phone_feed::Binding { computer: [1; 32], device: [2; 32], epoch: [3; 32] };
        let live = nova_phone_feed::Live { binding: b, request: vec![4; 65], decision: Some(vec![5; 65]), grant: 2, projects: vec!["p".into()],
            say: true, decide: false, awaiting_decision: true, decision_until: 0 };
        let r = registration(live.clone());
        assert_eq!((r.decision, r.decide, r.binding.device), (None, false, [2; 32]));
        assert_eq!(r.request, PublicKey { role: Role::Device, public: vec![4; 65] });
        let r = registration(nova_phone_feed::Live { decide: true, awaiting_decision: false, ..live });
        assert_eq!(r.decision, Some(PublicKey { role: Role::Decision, public: vec![5; 65] }));
        assert!(matches!(change(nova_phone_feed::Change::Tombstone(b)), Change::Tombstone(x) if x.epoch == [3; 32]));
    }
}
