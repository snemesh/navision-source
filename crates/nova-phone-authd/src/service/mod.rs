// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.novaos.Phone1` object: the pairing automaton, the root key and the registry behind one door on the
//! system bus. Only the computer's owner user may call (its uid is stored at init; the bus says who calls, not the
//! caller). Each call does its work on a thread of its own, so a question the person takes minutes over or an
//! `fsync` never holds the bus; the automaton is behind one lock that is never held across a question.
//!
//! The D-C feed: `Snapshot`, `Since`, the `Changed` signal after every update, `Acknowledge` from the owner once it
//! applied an update and cut off what it covered, and the `Acknowledged` signal for whoever waits on a revoke. A
//! `Subscribe`d owner keeps the service up while its name lives (the main thread watches the bus for its end).
//!
//! `Retire`, from whoever runs the service (root's installer after it put a newer program in place): the service
//! ends once nothing is in progress, subscribed owners or not, and systemd starts the new program in its place.
pub mod ask;
#[cfg(test)]
mod changed_tests;

use ask::Ask;
use nova_phone::trust::{encode, key_id, Body, Commit, Declaration, Id, Role};
use nova_phone_authd::{Activation, Clock, DiskRegistry, FileKey, Kernel, Pairings, RootKey, SystemClock, Wanted};
use nova_phone_feed::{bus, Message};
use std::{collections::BTreeSet, sync::{atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}, mpsc::Sender, Arc, Mutex, MutexGuard}};
use zbus::{fdo::DBusProxy, message::Header, names::BusName, object_server::SignalEmitter};

pub type Core = Pairings<FileKey, DiskRegistry<SystemClock>, Kernel>;

/// Questions open at once: the automaton keeps at most a few offers, each asked once.
const MAX_ASKING: usize = 4;
/// Calls in progress at once, each on a thread of its own: the owner makes a few at a time (a pairing's frames, the
/// feed); more is a fault or a flood, answered `Busy` before a thread is made.
const MAX_CALLS: usize = 16;
/// Subscribed owners at once, each followed by a thread that sleeps until its bus name goes.
const MAX_SUBSCRIBERS: usize = 4;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.novaos.Phone1.Error")]
pub enum PhoneError {
    #[zbus(error)]
    ZBus(zbus::Error),
    /// The authority refused: the reason is the automaton's or the registry's.
    Refused(String),
    NotAllowed(String),
    Busy(String),
    Failed(String),
}

fn refused(reason: &'static str) -> PhoneError { PhoneError::Refused(reason.into()) }

/// What the main thread hears: any call (it restarts the idle wait), the end of a call and the end of a subscriber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event { Call, Done, Gone }

/// What the main thread watches to know the service is idle.
#[derive(Default)]
pub struct Load {
    /// Calls in progress (a question open counts).
    pub busy: AtomicUsize,
    /// Unique bus names of the owners subscribed to the feed.
    pub subscribers: Mutex<BTreeSet<String>>,
    /// `Retire` was asked: subscribers no longer keep the service up, only work in progress does.
    pub retiring: AtomicBool,
}

impl Load {
    pub fn idle(&self) -> bool { self.busy.load(Ordering::SeqCst) == 0 && (self.retiring() || lock(&self.subscribers).is_empty()) }
    pub fn retiring(&self) -> bool { self.retiring.load(Ordering::SeqCst) }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub struct Phone {
    core: Arc<Mutex<Core>>,
    ask: Arc<dyn Ask>,
    owner: u32,
    load: Arc<Load>,
    events: Mutex<Sender<Event>>,
    /// Offers whose question is open: a repeated reveal never opens a second window.
    asking: Arc<Mutex<BTreeSet<Id>>>,
    next: AtomicU64,
}

/// Counts a call as busy for as long as it lives, and tells the main thread of its end: that thread waits without
/// a timer while a call is in progress, so the end of the last one is what starts its idle wait.
pub struct Busy(Arc<Load>, Sender<Event>);
impl Busy {
    /// Counts one more call and tells of it; `None` when `most` are in progress already.
    pub fn begin(load: &Arc<Load>, events: &Sender<Event>, most: usize) -> Option<Self> {
        if load.busy.fetch_add(1, Ordering::SeqCst) >= most {
            load.busy.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        let _ = events.send(Event::Call);
        Some(Self(load.clone(), events.clone()))
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
        let _ = self.1.send(Event::Done);
    }
}

/// Runs `work` on a thread of its own and waits for it without holding the bus.
async fn off<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, PhoneError> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::Builder::new().name("nova-phone-authd-call".into()).spawn(move || { let _ = tx.send_blocking(work()); })
        .map_err(|e| PhoneError::Failed(format!("no thread for the call: {e}")))?;
    rx.recv().await.map_err(|_| PhoneError::Failed("the call's thread is gone".into()))
}

/// Why no offer was made. «Too many» comes with the seconds until the first pairing under way ends (`frees_at`),
/// so the person is told when to press again and not only that they cannot.
pub(crate) fn no_offer(why: &'static str, frees_at: Option<u64>, now: u64) -> PhoneError {
    match frees_at {
        Some(end) if why == bus::offers::TOO_MANY => PhoneError::Refused(bus::offers::refusal(end.saturating_sub(now))),
        _ => refused(why),
    }
}

fn id(bytes: &[u8]) -> Result<Id, PhoneError> { bytes.try_into().map_err(|_| PhoneError::Refused("an id is 32 bytes".into())) }

fn now() -> u64 { SystemClock.now() }

/// The user this process runs as; `None` when `/proc` does not say (then nobody retires it).
fn own_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Takes question `cancel_id` back at Unix second `end` unless the returned sender is dropped first (the answer
/// came). One sleeping thread per open question, woken only by its end or its answer.
fn close_at(ask: Arc<dyn Ask>, cancel_id: String, end: u64) -> std::sync::mpsc::Sender<()> {
    let (answered, wait) = std::sync::mpsc::channel::<()>();
    let left = std::time::Duration::from_secs(end.saturating_sub(now()));
    let spawned = std::thread::Builder::new().name("nova-phone-authd-deadline".into()).spawn(move || {
        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(left) { ask.cancel(&cancel_id); }
    });
    if let Err(err) = spawned { tracing::warn!(%err, "no thread to close the window at the offer's end"); }
    answered
}

impl Phone {
    pub fn new(core: Core, ask: Arc<dyn Ask>, owner: u32, load: Arc<Load>, events: Sender<Event>) -> Self {
        Self {
            core: Arc::new(Mutex::new(core)), ask, owner, load, events: Mutex::new(events), asking: Arc::default(),
            next: AtomicU64::new(1),
        }
    }

    /// The pairing automaton, for the main thread: it asks how long a pairing in progress still lives.
    pub fn core(&self) -> Arc<Mutex<Core>> { self.core.clone() }

    /// Who calls, by the bus's word: its unique name and its user.
    async fn caller(conn: &zbus::Connection, hdr: &Header<'_>) -> Result<(String, u32), PhoneError> {
        let sender = hdr.sender().ok_or_else(|| PhoneError::NotAllowed("no caller".into()))?.to_string();
        let name = BusName::try_from(sender.as_str()).map_err(|e| PhoneError::NotAllowed(e.to_string()))?;
        let uid = DBusProxy::new(conn).await?.get_connection_unix_user(name).await.map_err(|e| PhoneError::Failed(format!("who is calling: {e}")))?;
        Ok((sender, uid))
    }

    /// The caller must be the owner user, by the bus's word; counts the call as busy.
    async fn admit(&self, conn: &zbus::Connection, hdr: &Header<'_>) -> Result<(String, Busy), PhoneError> {
        let (sender, uid) = Self::caller(conn, hdr).await?;
        if uid != self.owner { return Err(PhoneError::NotAllowed("only the computer's owner talks to the phone authority".into())); }
        let busy = Busy::begin(&self.load, &lock(&self.events), MAX_CALLS).ok_or_else(|| PhoneError::Busy(format!("{MAX_CALLS} calls are in progress")))?;
        Ok((sender, busy))
    }

    /// Runs `work` on the automaton, off the bus thread.
    async fn with<T: Send + 'static>(&self, work: impl FnOnce(&mut Core) -> Result<T, &'static str> + Send + 'static) -> Result<T, PhoneError> {
        let core = self.core.clone();
        off(move || work(&mut lock(&core))).await?.map_err(refused)
    }

    fn generation(&self) -> u64 { lock(&self.core).registry().snapshot().generation }

    /// `Changed` when the feed moved past `before` during a call: any call on the automaton sweeps first, and the end
    /// of an offer's or a decision key's window is an update the owner must hear of (#2801). Then `result`.
    async fn announced<T>(&self, emitter: &SignalEmitter<'_>, before: u64, result: Result<T, PhoneError>) -> Result<T, PhoneError> {
        let after = self.generation();
        if after != before { Self::changed(emitter, after).await?; }
        result
    }

    fn cancel_id(&self) -> String { format!("nova-phone-authd-{}-{}", std::process::id(), self.next.fetch_add(1, Ordering::Relaxed)) }

    /// `work` (a question to the person) unless the caller leaves the bus first: then the window is taken back at
    /// once and the answer is «no» (the work's own thread ends with polkit's refusal).
    async fn while_caller_lives<T>(&self, conn: &zbus::Connection, sender: &str, cancel_id: String,
        work: impl std::future::Future<Output = Result<T, PhoneError>>) -> Result<T, PhoneError> {
        let gone = async {
            match caller_gone(conn, sender).await {
                Ok(()) => None,
                Err(err) => {
                    // Not followed: the question still ends at its own deadline.
                    tracing::warn!(%err, "cannot follow the caller during a question");
                    std::future::pending().await
                }
            }
        };
        match futures_lite::future::or(async { Some(work.await) }, gone).await {
            Some(answer) => answer,
            None => {
                tracing::info!(sender, "the caller left during the question: its window is taken back");
                let ask = self.ask.clone();
                off(move || ask.cancel(&cancel_id)).await?;
                Err(PhoneError::Failed("the caller left the bus".into()))
            }
        }
    }
}

/// Returns once `sender`'s name is gone from the bus (at once if it already is).
async fn caller_gone(conn: &zbus::Connection, sender: &str) -> zbus::Result<()> {
    use futures_lite::StreamExt;
    let proxy = DBusProxy::new(conn).await?;
    let mut changes = proxy.receive_name_owner_changed_with_args(&[(0, sender)]).await?;
    // Asked after the match exists: a name already gone is seen here, not missed.
    if !proxy.name_has_owner(BusName::try_from(sender)?).await? { return Ok(()); }
    while let Some(change) = changes.next().await {
        if change.args()?.new_owner().is_none() { return Ok(()); }
    }
    Ok(())
}

#[zbus::interface(name = "org.novaos.Phone1")]
impl Phone {
    /// A new offer for the QR: its encoded bytes.
    async fn offer(&self, projects: Vec<String>, say: bool, decide: bool, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<Vec<u8>, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let (core, before) = (self.core.clone(), self.generation());
        let offer = off(move || {
            let (mut core, now) = (lock(&core), now());
            core.offer(Wanted { projects, say, decide }, now).and_then(|offer| offer.encode()).map_err(|why| no_offer(why, core.frees_at(), now))
        }).await.and_then(|made| made);
        self.announced(&emitter, before, offer).await
    }

    /// The device's commitment: the authority's nonce, the same one for the same commitment.
    async fn commit(&self, commit: Vec<u8>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<Vec<u8>, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let before = self.generation();
        let nonce = self.with(move |core| core.commit(&Commit::decode(&commit)?, now())?.encode()).await;
        self.announced(&emitter, before, nonce).await
    }

    /// The reveal: asks the person about the object it gives and, on «yes», answers the signed receipt.
    async fn reveal(&self, offer: Vec<u8>, signed_intent: Vec<u8>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<Vec<u8>, PhoneError> {
        let (sender, _busy) = self.admit(conn, &hdr).await?;
        let before = self.generation();
        let offer = id(&offer)?;
        {
            let mut asking = lock(&self.asking);
            if asking.contains(&offer) { return Err(PhoneError::Busy("the question about this offer is open".into())); }
            if asking.len() >= MAX_ASKING { return Err(PhoneError::Busy("too many questions open".into())); }
            asking.insert(offer);
        }
        let (core, ask, asking) = (self.core.clone(), self.ask.clone(), self.asking.clone());
        let cancel_id = self.cancel_id();
        let (caller, question) = (sender.clone(), cancel_id.clone());
        let work = off(move || {
            let answer = (|| {
                let pending = lock(&core).reveal(&offer, &signed_intent, now())?;
                // The window closes when the offer ends: an answer after it signs nothing anyway.
                let answered = close_at(ask.clone(), question.clone(), pending.expires);
                // The lock is not held while the person decides; the automaton checks the registry again after.
                let yes = ask.ask(&caller, &ask::pairing(&pending), &question).unwrap_or_else(|why| {
                    tracing::warn!(why, "nobody could be asked: the answer is no");
                    false
                });
                drop(answered);
                lock(&core).decide(&offer, &pending.digest(), yes, now())
            })();
            lock(&asking).remove(&offer);
            answer.map_err(refused)
        });
        let receipt = self.while_caller_lives(conn, &sender, cancel_id, async { work.await? }).await;
        self.announced(&emitter, before, receipt).await
    }

    /// A repeated reveal of a registered offer: the stored receipt, only for byte-identical bytes (review 587, 3).
    async fn again(&self, offer: Vec<u8>, signed_intent: Vec<u8>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<Vec<u8>, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let offer = id(&offer)?;
        let before = self.generation();
        let receipt = self.with(move |core| core.again(&offer, &signed_intent, now())).await;
        self.announced(&emitter, before, receipt).await
    }

    /// One confirmation of the device: `bus::WAITING`, `ACTIVE` or `DECIDES`.
    async fn confirm(&self, signed: Vec<u8>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<u32, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let before = self.generation();
        let activation = self.with(move |core| core.confirm(&signed, now())).await;
        let activation = self.announced(&emitter, before, activation).await?;
        Ok(match activation { Activation::Waiting => bus::WAITING, Activation::Active => bus::ACTIVE, Activation::Decides => bus::DECIDES })
    }

    /// The signed declaration in force; empty before the first.
    async fn declaration(&self, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> Result<Vec<u8>, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        Ok(lock(&self.core).registry().declared().map(|(signed, _)| signed.to_vec()).unwrap_or_default())
    }

    /// New working keys of the owner (TLS SPKI digest and response key) for application profile `application`: signed
    /// by the root only after the person allowed it, then in force.
    async fn declare(&self, application: u16, transport: Vec<u8>, response: Vec<u8>, #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<Vec<u8>, PhoneError> {
        let (sender, _busy) = self.admit(conn, &hdr).await?;
        let (transport, response) = (id(&transport)?, id(&response)?);
        let (core, ask) = (self.core.clone(), self.ask.clone());
        let cancel_id = self.cancel_id();
        let (caller, question) = (sender.clone(), cancel_id.clone());
        let work = off(move || -> Result<Vec<u8>, &'static str> {
            let (signed, generation) = {
                let core = lock(&core);
                let generation = core.registry().declared().map_or(1, |(_, g)| g + 1);
                let computer = key_id(Role::Root, &core.key().public());
                let body = Body::Declaration(Declaration { computer, generation, application, transport, response });
                (core.key().sign(body)?, generation)
            };
            // Signed in memory only: stored and released after «yes» about its digest.
            let digest = signed.digest()?;
            if !ask.ask(&caller, &ask::declaration(&digest, generation), &question).unwrap_or(false) { return Err("refused by the person"); }
            let bytes = encode(&signed)?;
            lock(&core).registry_mut().declare(&bytes)?;
            Ok(bytes)
        });
        let signed = self.while_caller_lives(conn, &sender, cancel_id, async { work.await?.map_err(refused) }).await?;
        Self::changed(&emitter, self.generation()).await?;
        Ok(signed)
    }

    /// Ends the device's registrations for good; the feed's generation that carries it. Asks nobody: a revoke only
    /// takes away (plan D-A). The person is told it is done when `Acknowledged` reaches this generation.
    async fn revoke(&self, device: Vec<u8>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<u64, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let device = id(&device)?;
        self.with(move |core| core.registry_mut().revoke(&device)).await?;
        let generation = self.generation();
        Self::changed(&emitter, generation).await?;
        Ok(generation)
    }

    /// The whole feed now: a `nova_phone_feed::Message::Snapshot` as JSON.
    async fn snapshot(&self, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> Result<String, PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let snapshot = lock(&self.core).registry().snapshot();
        serde_json::to_string(&Message::Snapshot(snapshot)).map_err(|e| PhoneError::Failed(e.to_string()))
    }

    /// The updates after `generation` as a JSON list of `Message::Update`; `(false, "")` when the log no longer
    /// reaches back that far (take a snapshot).
    async fn since(&self, generation: u64, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> Result<(bool, String), PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        let updates = lock(&self.core).registry().since(generation).map_err(refused)?;
        let Some(updates) = updates else { return Ok((false, String::new())) };
        let messages: Vec<Message> = updates.into_iter().map(Message::Update).collect();
        Ok((true, serde_json::to_string(&messages).map_err(|e| PhoneError::Failed(e.to_string()))?))
    }

    /// The owner applied the feed up to `generation` and cut off what it covered.
    async fn acknowledge(&self, generation: u64, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Result<(), PhoneError> {
        let (_, _busy) = self.admit(conn, &hdr).await?;
        // Stored under the registry: the service going idle does not forget it.
        if self.with(move |core| core.registry_mut().acknowledge(generation)).await? { Self::acknowledged(&emitter, generation).await?; }
        Ok(())
    }

    /// The caller follows the feed: the service stays up while its bus name lives.
    async fn subscribe(&self, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> Result<(), PhoneError> {
        let (sender, _busy) = self.admit(conn, &hdr).await?;
        {
            let mut subscribers = lock(&self.load.subscribers);
            if subscribers.contains(&sender) { return Ok(()); }
            if subscribers.len() >= MAX_SUBSCRIBERS { return Err(PhoneError::Busy(format!("{MAX_SUBSCRIBERS} owners follow the feed"))); }
            subscribers.insert(sender.clone());
        }
        let (bus, load, events) = (zbus::blocking::Connection::from(conn.clone()), self.load.clone(), lock(&self.events).clone());
        let watch = move || {
            // Wakes only on this one name's change; ends with it.
            let gone = |name: &str| zbus::blocking::fdo::DBusProxy::new(&bus).and_then(|proxy| {
                let changes = proxy.receive_name_owner_changed_with_args(&[(0, name)])?;
                // Subscribed after the match exists: a name already gone is seen here, not missed.
                if proxy.name_has_owner(BusName::try_from(name)?)? {
                    for change in changes { if change.args()?.new_owner().is_none() { break; } }
                }
                Ok(())
            });
            if let Err(err) = gone(&sender) { tracing::warn!(%err, "cannot follow a subscriber; it counts as gone"); }
            lock(&load.subscribers).remove(&sender);
            let _ = events.send(Event::Gone);
        };
        std::thread::Builder::new().name("nova-phone-authd-subscriber".into()).spawn(watch).map_err(|e| PhoneError::Failed(e.to_string()))?;
        Ok(())
    }

    /// A newer program is in place (`scripts/install-phone --keep-running`): the service ends by itself once no
    /// call, no question and no pairing is in progress — followers of the feed do not hold it — with
    /// [`crate::RETIRED`], on which systemd starts the new program at once (`nova-phone-authd.service`). Only the
    /// user the service itself runs as may ask: root, whose installer it is. It takes nothing away and cuts
    /// nothing short, so it asks nobody.
    async fn retire(&self, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> Result<(), PhoneError> {
        let (sender, uid) = Self::caller(conn, &hdr).await?;
        if Some(uid) != own_uid() { return Err(PhoneError::NotAllowed("only the user the service runs as retires it".into())); }
        tracing::info!(sender, "asked to retire: ends once nothing is in progress");
        self.load.retiring.store(true, Ordering::SeqCst);
        // Wakes the main thread to look again.
        let _ = lock(&self.events).send(Event::Call);
        Ok(())
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>, generation: u64) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn acknowledged(emitter: &SignalEmitter<'_>, generation: u64) -> zbus::Result<()>;
}
