// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone registry feed (docs/phone/b2-production-plan.md, D-C): what the root authority tells the owner in
//! `nova-agentd` about the registry — one whole snapshot, then updates numbered by a generation that grows by
//! exactly one per update. Only ACTIVE registrations appear: one registered but not yet confirmed by the device's
//! keys is never in a snapshot or an update (docs/phone/b2-pairing-transport.md, «Terminal success»).
//!
//! Typed values and the bus names ([`bus`]); the calls themselves are the authority's (`nova-phone-authd`). New fields
//! come with `#[serde(default)]`; unknown ones are ignored, so an older reader keeps reading.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// SHA-256 sized ids: key ids, digests, device ids, registration epochs.
pub type Id = [u8; 32];

/// Where the root authority answers on the system bus. Only root may own the name (its D-Bus policy), which is how
/// the owner knows the feed is the authority's.
pub mod bus {
    pub const NAME: &str = "org.novaos.Phone1";
    pub const PATH: &str = "/org/novaos/Phone1";
    pub const INTERFACE: &str = "org.novaos.Phone1";
    /// The polkit action a pairing and a key rotation ask for: `auth_admin`, never kept.
    pub const ACTION: &str = "eu.novaos.phone.pair";
    /// What a confirmation leaves the registration at (`Confirm`'s answer).
    pub const WAITING: u32 = 0;
    pub const ACTIVE: u32 = 1;
    pub const DECIDES: u32 = 2;

    /// The question the authority hands polkit and NovaOS's polkit agent shows (`nova_polkit::phone`): the keys of
    /// its details, packed into polkit's message after [`MESSAGE_PREFIX`](question::MESSAGE_PREFIX).
    pub mod question {
        pub const MESSAGE_PREFIX: &str = "nova-phone:";
        /// `pair` or `declare`.
        pub const KIND: &str = "phone.kind";
        /// Hex digest of the object the answer is about.
        pub const PENDING: &str = "phone.pending";
        /// Six digits.
        pub const CODE: &str = "phone.code";
        pub const DEVICE: &str = "phone.device";
        /// `yes` or `no`.
        pub const REPLACES: &str = "phone.replaces";
        /// A JSON array of project names.
        pub const PROJECTS: &str = "phone.projects";
        pub const SAY: &str = "phone.say";
        pub const DECIDE: &str = "phone.decide";
        /// Of a `declare`: the declaration's generation.
        pub const GENERATION: &str = "phone.generation";
    }

    /// `Offer`'s refusal while every pairing the authority holds at once is under way: a device answered each of
    /// their codes, so none can be taken back for a new one. The authority is installed apart from the release, so
    /// these words are the contract: an authority that does not say when a place frees says them alone.
    pub mod offers {
        pub const TOO_MANY: &str = "too many offers";
        const FREE_IN: &str = ": free in ";

        /// The refusal with the seconds until a pairing under way ends and a new code can be made.
        pub fn refusal(seconds: u64) -> String { format!("{TOO_MANY}{FREE_IN}{seconds} s") }

        /// Reads a refusal: `None` — another reason; `Some(None)` — too many, no time said (an older authority);
        /// `Some(Some(seconds))` — too many, and when a place frees.
        pub fn wait(reason: &str) -> Option<Option<u64>> {
            let rest = reason.strip_prefix(TOO_MANY)?;
            Some(rest.strip_prefix(FREE_IN).and_then(|t| t.strip_suffix(" s")).and_then(|n| n.parse().ok()))
        }
    }
}

/// One registration of one device: the computer's key id, the device and the random epoch of this registration. A
/// tombstoned binding never comes back; a new pairing of the device has a new epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Binding { pub computer: Id, pub device: Id, pub epoch: Id }

/// An active registration as the owner serves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Live {
    pub binding: Binding,
    /// The request key (P-256, uncompressed SEC1).
    pub request: Vec<u8>,
    /// The human-decision key, only once it proved its possession; `None` otherwise.
    pub decision: Option<Vec<u8>>,
    /// Revision of the grants below.
    pub grant: u64,
    /// Sorted, unique.
    pub projects: Vec<String>,
    pub say: bool,
    /// Granted AND the decision key proved itself: the registration is «decision-confirmed» (review 587 item 4).
    pub decide: bool,
    /// The registration is «active» (link and request keys confirmed: admission works) and has a registered decision
    /// key that has not confirmed yet; its decisions are not served until an update says `decide`.
    #[serde(default)]
    pub awaiting_decision: bool,
    /// While `awaiting_decision`: Unix seconds until which the decision key may still confirm. Past it the
    /// registration is active without decisions for good, and an update with `awaiting_decision: false` says so.
    #[serde(default)]
    pub decision_until: u64,
}

/// One change, in the order the registry made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    /// A registration became active, or an active one changed (its decision key proved itself).
    Live(Live),
    /// Revoked or replaced for good.
    Tombstone(Binding),
    /// Another signed declaration is in force: its digest.
    Declaration(Id),
}

/// The whole registry at `generation`: every active registration and every tombstone ever issued.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub generation: u64,
    /// The declaration in force; `None` before the first one (the owner then serves nothing).
    pub declaration: Option<Id>,
    pub registrations: Vec<Live>,
    pub tombstones: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update { pub generation: u64, pub change: Change }

/// What travels from the authority to the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Snapshot(Snapshot),
    Update(Update),
}

impl Live {
    /// The form every producer and reader holds to: a decision right only with a decision key, projects sorted.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.decide && self.decision.is_none() { return Err("a decision right without a decision key"); }
        if self.awaiting_decision && self.decision.is_some() { return Err("a confirmed decision key still awaited"); }
        if !self.projects.windows(2).all(|p| p[0] < p[1]) { return Err("projects not sorted and unique"); }
        Ok(())
    }
}

impl Snapshot {
    /// Each binding once, none both live and tombstoned, every registration well formed.
    pub fn check(&self) -> Result<(), &'static str> {
        let tombs: BTreeSet<_> = self.tombstones.iter().collect();
        if tombs.len() != self.tombstones.len() { return Err("a tombstone twice"); }
        let mut live = BTreeSet::new();
        for registration in &self.registrations {
            registration.check()?;
            if !live.insert(registration.binding) { return Err("a registration twice"); }
            if tombs.contains(&registration.binding) { return Err("a tombstoned registration is live"); }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(n: u8) -> Live {
        Live {
            binding: Binding { computer: [1; 32], device: [n; 32], epoch: [n + 1; 32] },
            request: vec![4; 65], decision: None, grant: 1, projects: vec!["a".into(), "b".into()], say: true, decide: false,
            awaiting_decision: false, decision_until: 0,
        }
    }

    #[test]
    fn too_many_offers_says_when_and_an_older_authoritys_words_read_too() {
        use bus::offers::{refusal, wait, TOO_MANY};
        assert_eq!(refusal(137), "too many offers: free in 137 s");
        assert_eq!(wait(&refusal(137)), Some(Some(137)));
        assert_eq!(wait(TOO_MANY), Some(None), "the authority before 2026-11-26 says no time");
        assert_eq!(wait("too many offers: whatever comes later"), Some(None), "words not known yet are still this refusal");
        assert_eq!(wait("projects not valid"), None);
    }

    #[test]
    fn messages_round_trip_and_ignore_unknown_fields() {
        let snapshot = Message::Snapshot(Snapshot { generation: 3, declaration: Some([9; 32]), registrations: vec![live(2)], tombstones: vec![] });
        let update = Message::Update(Update { generation: 4, change: Change::Tombstone(live(2).binding) });
        for message in [snapshot, update] {
            let text = serde_json::to_string(&message).unwrap();
            assert_eq!(serde_json::from_str::<Message>(&text).unwrap(), message);
        }
        let mut value = serde_json::to_value(Message::Update(Update { generation: 5, change: Change::Tombstone(live(2).binding) })).unwrap();
        value["Update"]["later"] = serde_json::json!(true);
        assert!(matches!(serde_json::from_value::<Message>(value).unwrap(), Message::Update(Update { generation: 5, .. })));
    }

    #[test]
    fn a_snapshot_holds_each_binding_once_and_never_live_and_dead() {
        let mut snapshot = Snapshot { generation: 1, declaration: None, registrations: vec![live(2), live(5)], tombstones: vec![live(7).binding] };
        snapshot.check().unwrap();
        snapshot.tombstones.push(live(5).binding);
        assert!(snapshot.check().is_err());
        snapshot.tombstones.pop();
        snapshot.registrations.push(live(2));
        assert!(snapshot.check().is_err());
        let mut deciding = live(3);
        deciding.decide = true;
        assert!(deciding.check().is_err());
        deciding.decision = Some(vec![5; 65]);
        deciding.check().unwrap();
    }
}
