// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Durable delivery ledger of the production owner: one row per (binding, client message id) of a Say (and, behind the
//! profile, a Decide), reserved BEFORE the Hub is asked and accepted only after the Hub's durable admission. A repeat
//! of the same id answers from the row: the same intent → its outcome, another intent → `Conflict`. A row reserved but
//! not accepted (crash, lost answer) stays `Uncertain` for good: it is never replayed by itself.
//!
//! Stated limit (plan D-F, H5): the ledger lives in the user's state; restoring an older copy makes an old message id
//! look unused, so a retried Say may be delivered twice. Nothing here can detect that without an independent anchor.
use nova_phone::app::{digest, Binding, Id, Intent, Outcome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where the ledger's snapshot lives. `save` is durable when it returns (or the ledger freezes).
pub(crate) trait Store {
    /// The last saved bytes; `None` only for a store never saved to.
    fn load(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save(&mut self, bytes: &[u8]) -> std::io::Result<()>;
}

/// Rows the ledger may hold: when full, new deliveries are refused; rows are never evicted (contract §7).
pub(crate) const QUOTA: usize = 1024;
/// Largest snapshot accepted from the store, a little above what `QUOTA` rows encode to.
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub(crate) enum LedgerError {
    /// A save failed earlier: no mutation until the owner is restarted and the store checked.
    Frozen,
    Quota,
    /// Not an intent with a client message id.
    NotDelivery,
    /// Unknown row on accept, or its digest changed.
    Mismatch,
    /// The stored snapshot is absent where it must be, malformed, or of another version.
    Corrupt(&'static str),
    Store(std::io::Error),
}

impl std::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frozen => f.write_str("delivery ledger frozen after a failed write"),
            Self::Quota => f.write_str("delivery ledger full"),
            Self::NotDelivery => f.write_str("not a delivery"),
            Self::Mismatch => f.write_str("delivery row missing or changed"),
            Self::Corrupt(why) => write!(f, "delivery ledger refused: {why}"),
            Self::Store(e) => write!(f, "delivery ledger store: {e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reservation { New, Known(Outcome) }

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Row { key: Id, value: Id, accepted: bool }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot { version: u8, namespace: Id, rows: Vec<Row> }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope { payload: String, checksum: Id }

pub(crate) struct Ledger<S> {
    store: S,
    /// Random per ledger: names this ledger's identity in the owner's other state.
    namespace: Id,
    rows: BTreeMap<Id, Row>,
    healthy: bool,
}

impl<S: Store> Ledger<S> {
    /// `init` creates the first snapshot and requires an empty store; otherwise a missing snapshot is refused.
    pub fn open(mut store: S, init: bool, namespace: Id) -> Result<Self, LedgerError> {
        let loaded = store.load().map_err(LedgerError::Store)?;
        let (namespace, rows) = match (init, loaded) {
            (true, None) => (namespace, BTreeMap::new()),
            (true, Some(_)) => return Err(LedgerError::Corrupt("ledger exists")),
            (false, None) => return Err(LedgerError::Corrupt("ledger missing")),
            (false, Some(bytes)) => decode(&bytes)?,
        };
        let mut ledger = Self { store, namespace, rows, healthy: true };
        if init { let rows = ledger.rows.clone(); ledger.save(rows)?; }
        Ok(ledger)
    }

    pub fn namespace(&self) -> Id { self.namespace }

    /// The store, for the tests' injected failures.
    #[cfg(test)]
    pub(super) fn store_mut(&mut self) -> &mut S { &mut self.store }

    fn save(&mut self, rows: BTreeMap<Id, Row>) -> Result<(), LedgerError> {
        let payload = serde_json::to_string(&Snapshot { version: 1, namespace: self.namespace, rows: rows.values().cloned().collect() })
            .map_err(|_| LedgerError::Corrupt("encode"))?;
        let bytes = serde_json::to_vec(&Envelope { checksum: digest(payload.as_bytes()), payload }).map_err(|_| LedgerError::Corrupt("encode"))?;
        if let Err(e) = self.store.save(&bytes) {
            // The store may hold the old or the new state: neither is trusted until a restart reads it back.
            self.healthy = false;
            return Err(LedgerError::Store(e));
        }
        self.rows = rows;
        Ok(())
    }

    fn row(intent: &Intent, b: &Binding) -> Result<Row, LedgerError> {
        let key = intent.delivery_key(b).map_err(|_| LedgerError::NotDelivery)?;
        let value = intent.delivery_digest(b).map_err(|_| LedgerError::NotDelivery)?;
        Ok(Row { key, value, accepted: false })
    }

    /// Before the Hub is asked: `New` (now reserved, durably) or the outcome of this id's earlier delivery.
    pub fn reserve(&mut self, intent: &Intent, b: &Binding) -> Result<Reservation, LedgerError> {
        if !self.healthy { return Err(LedgerError::Frozen); }
        let row = Self::row(intent, b)?;
        if let Some(known) = self.rows.get(&row.key) {
            return Ok(Reservation::Known(if known.value != row.value { Outcome::Conflict }
                else if known.accepted { Outcome::Accepted } else { Outcome::Uncertain }));
        }
        if self.rows.len() >= QUOTA { return Err(LedgerError::Quota); }
        let mut rows = self.rows.clone();
        rows.insert(row.key, row);
        self.save(rows)?;
        Ok(Reservation::New)
    }

    /// After the Hub's durable admission of exactly this intent.
    pub fn accept(&mut self, intent: &Intent, b: &Binding) -> Result<(), LedgerError> {
        if !self.healthy { return Err(LedgerError::Frozen); }
        let row = Self::row(intent, b)?;
        let mut rows = self.rows.clone();
        let known = rows.get_mut(&row.key).ok_or(LedgerError::Mismatch)?;
        if known.value != row.value { return Err(LedgerError::Mismatch); }
        if known.accepted { return Ok(()); }
        known.accepted = true;
        self.save(rows)
    }

    /// Takes back the reservation of exactly this intent, known not applied: the consumer refused it before any effect
    /// (an archive whose tree went to work since it was checked, `ResultBody::AtWork`). Its id is unused again.
    pub fn release(&mut self, intent: &Intent, b: &Binding) -> Result<(), LedgerError> {
        if !self.healthy { return Err(LedgerError::Frozen); }
        let row = Self::row(intent, b)?;
        let mut rows = self.rows.clone();
        match rows.get(&row.key) {
            Some(known) if known.value == row.value && !known.accepted => { rows.remove(&row.key); }
            _ => return Err(LedgerError::Mismatch),
        }
        self.save(rows)
    }

    /// Whether a message id of this binding is in the ledger: `Some(true)` accepted, `Some(false)` reserved and not
    /// known accepted, `None` not in this ledger (never «never delivered»). The key depends on the id alone.
    pub fn by_message(&self, message: &[u8; 16], b: &Binding) -> Result<Option<bool>, LedgerError> {
        if !self.healthy { return Err(LedgerError::Frozen); }
        let probe = Intent::Say { target: nova_phone::app::Target { project: String::new(), session: 0, incarnation: [0; 32] }, text: String::new(),
            message: *message };
        let key = probe.delivery_key(b).map_err(|_| LedgerError::NotDelivery)?;
        Ok(self.rows.get(&key).map(|row| row.accepted))
    }

    /// The row of a message id, read only: `None` means «not in this ledger», never «never delivered» (see above).
    pub fn status(&self, intent: &Intent, b: &Binding) -> Result<Option<Outcome>, LedgerError> {
        if !self.healthy { return Err(LedgerError::Frozen); }
        let row = Self::row(intent, b)?;
        Ok(self.rows.get(&row.key).map(|known| if known.value != row.value { Outcome::Conflict }
            else if known.accepted { Outcome::Accepted } else { Outcome::Uncertain }))
    }
}

fn decode(bytes: &[u8]) -> Result<(Id, BTreeMap<Id, Row>), LedgerError> {
    if bytes.len() > MAX_BYTES { return Err(LedgerError::Corrupt("ledger budget")); }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| LedgerError::Corrupt("envelope"))?;
    if digest(envelope.payload.as_bytes()) != envelope.checksum { return Err(LedgerError::Corrupt("checksum")); }
    let snapshot: Snapshot = serde_json::from_str(&envelope.payload).map_err(|_| LedgerError::Corrupt("snapshot"))?;
    let count = snapshot.rows.len();
    let rows: BTreeMap<Id, Row> = snapshot.rows.into_iter().map(|r| (r.key, r)).collect();
    if snapshot.version != 1 || snapshot.namespace == [0; 32] || rows.len() != count || count > QUOTA
        || rows.values().any(|r| r.key == [0; 32] || r.value == [0; 32]) {
        return Err(LedgerError::Corrupt("records"));
    }
    Ok((snapshot.namespace, rows))
}

/// The ledger in memory, for the tests (a «restart» reopens the same bytes).
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Memory { pub bytes: std::rc::Rc<std::cell::RefCell<Option<Vec<u8>>>>, pub fail: std::rc::Rc<std::cell::Cell<bool>> }

#[cfg(test)]
impl Store for Memory {
    fn load(&mut self) -> std::io::Result<Option<Vec<u8>>> { Ok(self.bytes.borrow().clone()) }
    fn save(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.fail.get() { return Err(std::io::Error::other("injected store failure")); }
        *self.bytes.borrow_mut() = Some(bytes.to_vec());
        Ok(())
    }
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
