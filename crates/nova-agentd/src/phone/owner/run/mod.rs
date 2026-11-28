// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The running owner of profile 1: every connection the relay's door hands over is served on its own thread —
//! TLS 1.3 under the owner's transport key (`tls`), the exporter as the channel, `Admission` (challenge, proof),
//! `A id` to the relay, then the intent's Hub turn (`consume`: `guard::release` in the real Hub actor, the consumer
//! call as the effect of `Gate::send`) and every byte after admission only through `Sockets`/`Writer`. The registry
//! comes from the feed (`feed::View`, `Cutoff`), Say through `delivery::Ledger`. Keys, clock and randomness are ports.
//! docs/phone/b2-owner-adapter.md, b2-stand.md (the composed tests of this module).
mod consume;
mod decide;
mod mode;
mod task_action;
mod companion;
mod voices;
mod media;
mod exchange;
mod talk;
#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod negative_tests;
#[cfg(test)]
mod decide_tests;
#[cfg(test)]
mod activity_tests;
#[cfg(test)]
mod mode_tests;
#[cfg(test)]
mod task_action_tests;
#[cfg(test)]
mod companion_tests;
#[cfg(test)]
mod voices_tests;
#[cfg(test)]
mod older_phone_tests;
#[cfg(test)]
mod capture_tests;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod placement_tests;
#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod talk_tests;
#[cfg(test)]
mod pair_client_tests;

use super::{admission::{Admission, Limits, Profile, Refusal}, budget::{self, Budget, Overflow}, cutoff::{Acknowledge, CutFailed, Cutoff}, delivery::Ledger,
    delivery_store::Dir, door::Door, feed::{Event, View}, gate::Gate, guard::Incarnations, ports::{Clock, Fresh, Respond}, streams::Sockets,
    tls::Transport};
use crate::{actor::Msg, phone::serve::cursor::Snapshots};
use nova_phone::app::{digest, Document, Id, PublicKey, Signed};
use ring::rand::{SecureRandom, SystemRandom};
use std::{os::unix::net::UnixStream, path::PathBuf, sync::{atomic::{AtomicU64, Ordering}, mpsc::Sender, Arc, Mutex},
    thread, time::Instant};

/// The registry view the owner reads and the feed writes: one `entry` is one hold of its lock.
pub(crate) type Registry = Arc<Mutex<View>>;
type Admitting = Admission<Registry, Key, Seconds, Random>;

/// The response key (`Role::Owner`), shared by admission, answers, cursors and stream frames.
#[derive(Clone)]
pub(crate) struct Key(pub Arc<dyn Respond + Send + Sync>);
impl Respond for Key {
    fn sign(&self, document: Document) -> Result<Signed, &'static str> { self.0.sign(document) }
}

/// `Clock`: whole seconds since this owner started (monotonic; never the peer's time).
#[derive(Clone)]
pub(crate) struct Seconds(Instant);
impl Clock for Seconds { fn now(&self) -> u64 { self.0.elapsed().as_secs() } }

/// `Fresh` from the system's CSPRNG.
pub(crate) struct Random;
impl Fresh for Random {
    fn fresh(&mut self) -> Id { let mut id = [0; 32]; SystemRandom::new().fill(&mut id).expect("system randomness"); id }
}

/// Incarnation of a session as the phone addresses it: the owner's ledger namespace, the session and the Hub's
/// creation stamp — a session id reused after a restart is another target.
#[derive(Clone)]
pub(crate) struct Incarnation(pub Id);
impl Incarnations for Incarnation {
    fn incarnation(&self, session: u64, created: i64) -> Id {
        digest(&[b"NAVISION-CONNECT-SESSION-INCARNATION\0".as_slice(), &self.0, &session.to_be_bytes(), &created.to_be_bytes()].concat())
    }
}

/// How one connection ended: what the owner answered, or why it closed without answering (logged; the peer sees only
/// the end, D-G).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Answered(&'static str),
    /// Admission or the release guard refused.
    Refused(Refusal),
    /// The gate refused a send or a registration: the binding was cut after its release.
    Cut,
    /// A pairing connection ended without a confirmation (`pair::Ended`).
    Pairing(super::pair::Ended),
    /// The connection budget refused a step (`budget::Overflow`).
    Over(Overflow),
    Failed(String),
}

/// The feed's acknowledgements, each with the number of live streams left at that moment (the cut's sockets are
/// shut and unregistered before `done`). Forwarded to the authority by the feed's transport.
#[derive(Clone, Default)]
pub(crate) struct Acks { sockets: Sockets, pub done: Arc<Mutex<Vec<(u64, usize)>>> }
impl Acknowledge for Acks {
    fn done(&mut self, generation: u64) {
        let live = self.sockets.count();
        if let Ok(mut done) = self.done.lock() { done.push((generation, live)); }
    }
}

/// Ids of the owner's Hub clients: far above the daemon's own counter.
static CLIENT: AtomicU64 = AtomicU64::new(1 << 61);
pub(crate) fn client_id() -> u64 { CLIENT.fetch_add(1, Ordering::Relaxed) }

/// What the owner runs on, shared by the door's connection threads and the feed.
pub(crate) struct Owner {
    pub view: Registry,
    pub gate: Gate,
    pub profile: Profile,
    pub admission: Mutex<Admitting>,
    /// Connection counts before and after authentication (H5); the time before `A id` is the relay's limit.
    pub budget: Mutex<Budget>,
    pub sockets: Sockets,
    cutoff: Mutex<Cutoff>,
    pub acks: Acks,
    pub ledger: Mutex<Ledger<Dir>>,
    pub incarnation: Incarnation,
    pub hub: Sender<Msg>,
    /// The Hub's journal folder (durable admission of a Say is read there).
    pub journals: PathBuf,
    pub snapshots: Arc<Mutex<Snapshots>>,
    pub clock: Seconds,
    pub transport: Arc<Transport>,
    pub key: Key,
    /// The public half of `key`: continuation cursors are verified against it.
    pub public: PublicKey,
    /// The root authority pairing connections are carried to; `None`: pairing connections are closed.
    pub authority: Option<Arc<dyn super::pair::Authority>>,
    pub pairings: super::pair::Slots,
    /// The staging store of media (plan R7); `None`: media intents are refused.
    pub media: Option<crate::phone::serve::media_store::MediaStore>,
    /// The desktop pictures are taken of for a phone (capture v1).
    pub desktop: Arc<dyn crate::phone::serve::capture::Desktop>,
    log: Option<Mutex<Sender<(u64, End)>>>,
}

pub(crate) struct Parts {
    pub hub: Sender<Msg>,
    pub journals: PathBuf,
    pub ledger: Ledger<Dir>,
    pub transport: Arc<Transport>,
    pub key: Key,
    pub public: PublicKey,
    pub authority: Option<Arc<dyn super::pair::Authority>>,
    pub media: Option<crate::phone::serve::media_store::MediaStore>,
    pub desktop: Arc<dyn crate::phone::serve::capture::Desktop>,
    pub profile: Profile,
    /// Where each connection's end is reported besides the daemon's log (the tests).
    pub log: Option<Sender<(u64, End)>>,
}

impl Owner {
    pub fn new(parts: Parts) -> std::io::Result<Arc<Self>> {
        let view = Registry::default();
        let clock = Seconds(Instant::now());
        let admission = Admission::new(view.clone(), parts.key.clone(), clock.clone(), Random, parts.profile, Limits::default());
        let start = clock.now();
        let sockets = Sockets::default();
        Ok(Arc::new(Self { gate: Gate::new(view.clone()), cutoff: Mutex::new(Cutoff::new(view.clone())), view, profile: parts.profile,
            admission: Mutex::new(admission), budget: Mutex::new(Budget::new(budget::Limits::default(), start)),
            acks: Acks { sockets: sockets.clone(), done: Arc::default() }, sockets,
            incarnation: Incarnation(parts.ledger.namespace()), ledger: Mutex::new(parts.ledger), hub: parts.hub, journals: parts.journals,
            snapshots: Arc::default(), clock, transport: parts.transport, key: parts.key, public: parts.public,
            authority: parts.authority, pairings: Default::default(), media: parts.media, desktop: parts.desktop,
            log: parts.log.map(Mutex::new) }))
    }

    /// One event of the registry feed through `Cutoff`: the view first, then the owed challenges (`Admission` as
    /// `Forget`) and streams (`Sockets`), then the acknowledgement.
    pub fn feed(&self, event: Event) -> Result<(), CutFailed> {
        let mut cutoff = self.cutoff.lock().map_err(|_| CutFailed)?;
        let mut admission = self.admission.lock().map_err(|_| CutFailed)?;
        cutoff.apply(event, &mut *admission, &mut self.sockets.clone(), &mut self.acks.clone())
    }

    fn ended(&self, id: u64, end: End) {
        match &end {
            End::Answered(_) => {}
            other => tracing::info!("phone: connection {id} ended: {other:?}"),
        }
        if let Some(log) = &self.log { if let Ok(log) = log.lock() { let _ = log.send((id, end)); } }
    }
}

/// The writing half of one relay's door: `A id` after TLS and proof (ids are the relay's own).
#[derive(Clone)]
pub(crate) struct Admit(Arc<Mutex<Door>>);
impl Admit {
    pub(super) fn admitted(&self, id: u64) -> std::io::Result<()> {
        self.0.lock().map_err(|_| std::io::Error::other("door poisoned"))?.admitted(id)
    }
}

/// One relay's door thread: every connection the relay hands over is served on its own thread until the door closes.
#[cfg(test)]
pub(crate) fn serve(owner: Arc<Owner>, door: UnixStream) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new().name("nova-phone-door".into()).spawn(move || serve_here(owner, door))
}

/// The same on this thread, until the door closes.
pub(crate) fn serve_here(owner: Arc<Owner>, door: UnixStream) {
    let Ok(writer) = door.try_clone() else { return };
    let admit = Admit(Arc::new(Mutex::new(Door::new(writer))));
    let mut door = Door::new(door);
    while let Ok(Some((id, stream))) = door.next() {
        let (owner, admit) = (owner.clone(), admit.clone());
        let spawned = thread::Builder::new().name("nova-phone-conn".into()).spawn(move || {
            let end = exchange::serve(&owner, &admit, id, stream);
            owner.ended(id, end);
        });
        if let Err(e) = spawned { tracing::warn!("phone: connection {id} not served: {e}"); }
    }
}
