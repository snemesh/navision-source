// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pairing connection at the owner (docs/phone/b2-pairing-transport.md, review 587): the owner never decides
//! pairing — it carries the trust-layer frames between the phone and the root authority (`Authority`, D-Bus
//! `org.novaos.Phone1`) in one strict order: Commit → (declaration, nonce) → reveal → receipt → confirmations.
//! The person's «yes» is the authority's polkit window, not anything on the connection.
//!
//! Review 587 in code: at most `MAX_TOTAL` pairing connections and ONE per offer — a newer one for the same offer
//! shuts the older down (the authority's state is untouched); an absolute deadline of the owner's own per connection
//! (`Deadlines`: the offer's life until the receipt, then the confirmation window), on which both directions are shut,
//! a blocked write included; the first frame is only a `Commit`, then only the reveal, then only confirmations; a
//! reveal of an offer already registered is answered by `again` (the stored receipt for byte-identical bytes), never
//! by a fallback.
use super::tls::Channel;
use nova_phone::trust::{self, Body, Commit, Id};
use std::{collections::BTreeMap, io, net::Shutdown, os::unix::net::UnixStream, sync::{Arc, Condvar, Mutex}, thread,
    time::{Duration, Instant}};

/// Pairing connections at once: pairing is a person at the computer, rarely more than one phone at a time.
pub(crate) const MAX_TOTAL: usize = 4;
/// Until the receipt: an offer lives at most this long from its making (the authority's `OFFER_LIFE`), the person's
/// window included; the owner never knows less than this, so it bounds the stage from the commit.
pub(crate) const UNTIL_RECEIPT: Duration = Duration::from_secs(trust::OFFER_SECONDS);
/// After the receipt: the window the device has to confirm its keys (the authority's confirmation window).
pub(crate) const CONFIRMATIONS: Duration = Duration::from_secs(trust::CONFIRM_SECONDS);
/// Largest trust-layer frame (the codec's own bound plus a signature), the same both ways.
pub(crate) const MAX_FRAME: usize = trust::MAX_PAIRING_FRAME;

/// Why the authority did not answer as asked. `Answered`: the offer already has its answer (registered) — the
/// owner then asks `again`. Everything else ends the connection (D-G: the phone sees only the end).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused { Answered, Other(String) }

/// The root authority as the owner reaches it (the adapter is the D-Bus client of `nova-phone-authd`).
pub(crate) trait Authority: Send + Sync {
    /// The signed declaration in force, encoded.
    fn declaration(&self) -> Result<Vec<u8>, Refused>;
    /// The encoded `Nonce` for an encoded `Commit` (the same one for the same commitment).
    fn commit(&self, commit: &[u8]) -> Result<Vec<u8>, Refused>;
    /// The reveal: blocks while the person decides; the encoded signed receipt on «yes».
    fn reveal(&self, offer: &Id, intent: &[u8]) -> Result<Vec<u8>, Refused>;
    /// A repeated reveal of a registered offer: the stored receipt, only for byte-identical bytes.
    fn again(&self, offer: &Id, intent: &[u8]) -> Result<Vec<u8>, Refused>;
    /// One confirmation (link, request or decision key).
    fn confirm(&self, signed: &[u8]) -> Result<u32, Refused>;
}

/// The live pairing connections: by offer, each with its socket (to shut a superseded one) and a generation.
#[derive(Default)]
pub(crate) struct Slots { live: Mutex<BTreeMap<Id, (u64, Arc<UnixStream>)>>, made: Mutex<u64> }

/// A held slot; dropping it frees the slot if still this connection's.
pub(crate) struct Slot<'a> { slots: &'a Slots, offer: Id, generation: u64 }

impl Slots {
    /// A slot for `offer`: a connection already holding this offer is shut (newest wins); beyond `MAX_TOTAL` other
    /// offers, refused.
    pub fn take(&self, offer: Id, socket: Arc<UnixStream>) -> Option<Slot<'_>> {
        let generation = { let mut made = self.made.lock().ok()?; *made += 1; *made };
        let mut live = self.live.lock().ok()?;
        if let Some((_, older)) = live.remove(&offer) {
            let _ = older.shutdown(Shutdown::Both);
        } else if live.len() >= MAX_TOTAL {
            return None;
        }
        live.insert(offer, (generation, socket));
        Some(Slot { slots: self, offer, generation })
    }
    #[cfg(test)]
    pub fn count(&self) -> usize { self.live.lock().map(|l| l.len()).unwrap_or(0) }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if let Ok(mut live) = self.slots.live.lock() {
            if live.get(&self.offer).is_some_and(|(g, _)| *g == self.generation) { live.remove(&self.offer); }
        }
    }
}

/// One connection's absolute deadline: a thread sleeps until it (or until the connection ends) and then shuts the
/// socket both ways — a peer that stops reading, or a stage that never ends, cannot hold the connection past it.
pub(crate) struct Deadline { state: Arc<(Mutex<(Instant, bool)>, Condvar)>, thread: Option<thread::JoinHandle<()>> }

impl Deadline {
    pub fn start(socket: Arc<UnixStream>, after: Duration) -> io::Result<Self> {
        let state = Arc::new((Mutex::new((Instant::now() + after, false)), Condvar::new()));
        let s = state.clone();
        let thread = thread::Builder::new().name("nova-phone-pair-deadline".into()).spawn(move || {
            let (lock, wake) = &*s;
            let Ok(mut held) = lock.lock() else { return };
            loop {
                let (at, done) = *held;
                if done { return; }
                let now = Instant::now();
                if now >= at { break; }
                held = match wake.wait_timeout(held, at - now) { Ok((h, _)) => h, Err(_) => return };
            }
            drop(held);
            let _ = socket.shutdown(Shutdown::Both);
        })?;
        Ok(Self { state, thread: Some(thread) })
    }

    /// The next stage's deadline, from now.
    pub fn renew(&self, after: Duration) {
        if let Ok(mut held) = self.state.0.lock() { held.0 = Instant::now() + after; }
        self.state.1.notify_all();
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        if let Ok(mut held) = self.state.0.lock() { held.1 = true; }
        self.state.1.notify_all();
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

/// How a pairing connection ended (logged; the peer sees only the end).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ended { Confirmed(u32), Refused(String), Busy, Grammar(&'static str), Failed(String) }

fn signed(bytes: &[u8]) -> Result<trust::Signed, Ended> { trust::decode(bytes).map_err(Ended::Grammar) }

/// The rest of a pairing connection whose first frame was `first` (already read, a trust-layer body). `admitted`
/// tells the relay the connection is past its handshake limit (`A id`), once the authority accepted the commit.
pub(crate) fn serve(channel: &mut Channel, raw: &Arc<UnixStream>, first: &[u8], slots: &Slots, authority: &dyn Authority,
    admitted: impl FnOnce() -> io::Result<()>) -> Ended {
    if first.len() > MAX_FRAME { return Ended::Grammar("pairing frame over its bound"); }
    let Ok(commit) = Commit::decode(first) else { return Ended::Grammar("the first pairing frame is only a Commit") };
    let Some(_slot) = slots.take(commit.offer, raw.clone()) else { return Ended::Busy };
    let refused = |r: Refused| Ended::Refused(format!("{r:?}"));
    let nonce = match authority.commit(first) { Ok(n) => n, Err(r) => return refused(r) };
    let deadline = match Deadline::start(raw.clone(), UNTIL_RECEIPT) { Ok(d) => d, Err(e) => return Ended::Failed(e.to_string()) };
    if let Err(e) = admitted() { return Ended::Failed(e.to_string()); }
    let declaration = match authority.declaration() { Ok(d) if !d.is_empty() => d, Ok(_) => return Ended::Refused("no declaration".into()),
        Err(r) => return refused(r) };
    if let Err(e) = channel.write_frame(&declaration).and_then(|_| channel.write_frame(&nonce)) { return Ended::Failed(e.to_string()); }
    // The reveal, only.
    let reveal = match channel.read_frame(MAX_FRAME) { Ok(b) => b, Err(e) => return Ended::Failed(e.to_string()) };
    match signed(&reveal) {
        Ok(s) if matches!(s.body, Body::PairIntent(ref i) if i.offer == commit.offer) => {}
        Ok(_) => return Ended::Grammar("after the nonce only the reveal of this offer"),
        Err(e) => return e,
    }
    let receipt = match authority.reveal(&commit.offer, &reveal) {
        Ok(r) => r,
        Err(Refused::Answered) => match authority.again(&commit.offer, &reveal) { Ok(r) => r, Err(r) => return refused(r) },
        Err(r) => return refused(r),
    };
    deadline.renew(CONFIRMATIONS);
    if let Err(e) = channel.write_frame(&receipt) { return Ended::Failed(e.to_string()); }
    // Confirmations, only, until the phone ends the connection.
    let mut state = None;
    loop {
        let frame = match channel.read_frame(MAX_FRAME) {
            Ok(b) => b,
            // The phone's end, orderly or not: success is never judged here (the phone's first Overview proves it).
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Ended::Failed(e.to_string()),
        };
        match signed(&frame) {
            Ok(s) if matches!(s.body, Body::PairConfirm { .. } | Body::RequestKey { .. } | Body::DecisionKey { .. }) => {}
            Ok(_) => return Ended::Grammar("after the receipt only confirmations"),
            Err(e) => return e,
        }
        match authority.confirm(&frame) { Ok(s) => state = Some(s), Err(r) => return refused(r) }
    }
    let _ = channel.close();
    drop(deadline);
    match state { Some(s) => Ended::Confirmed(s), None => Ended::Refused("no confirmation".into()) }
}

#[cfg(test)]
#[path = "pair_tests.rs"]
mod tests;
