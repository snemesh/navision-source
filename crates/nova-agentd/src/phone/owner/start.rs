// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Phone access, switched on by the user (plan R3): when `~/.config/nova/phone.json` names listening addresses, the
//! daemon runs the owner of profile 1 — the owner's keys (`keys`), the declaration in force at the root authority
//! (asking for a new one, through the person's window, only when it does not name these keys), the delivery ledger,
//! the registry feed (`bus::follow`), and one caged relay per address. It is brought up at the daemon's start, on its
//! own thread, and again whenever Настройки → Телефон asks (`access`): a start that failed — the person closed the
//! window, no window could be shown yet — is tried anew, and an address the file names now gets its relay, so the
//! first pairing needs no restart of the service. Without the file nothing starts, nothing listens and the authority
//! is never called. Every failure is logged and leaves phone access as it was; the daemon itself is unaffected.
use super::{admission::Profile, bus::{self, Bus}, delivery::Ledger, delivery_store::Dir, keys::{self, Keys}, layout, pair::Authority,
    ports::Fresh, relay, run::{self, Key, Owner, Parts, Random}, tls::Transport};
use crate::{actor::Msg, phone::serve::media_store::MediaStore};
#[cfg(feature = "phone-owner")]
use nova_agent::phone_access::Access;
use nova_phone_access::authority::Error;
use std::{net::SocketAddr, path::{Path, PathBuf}, sync::{mpsc::{self, Sender}, Arc, Mutex}};

/// The application profile served (D-F): text profile 1.
const APPLICATION: u16 = 1;

#[cfg(feature = "phone-owner")]
pub(crate) use nova_phone_access::access::{path as settings_path, read as settings};

/// Why phone access did not come up.
#[derive(Debug, PartialEq, Eq)]
enum Failed {
    /// The person did not allow the declaration of the owner's keys.
    Declined,
    Other(String),
}

impl From<String> for Failed {
    fn from(why: String) -> Self { Self::Other(why) }
}

/// The owner once it runs, the relay binary and the addresses its relays serve.
struct Running { owner: Arc<Owner>, relay: PathBuf, listening: Vec<SocketAddr> }

/// What the owner is made of besides the user's file: where its state lives, the root authority, the relay binary.
struct Place { root: PathBuf, authority: Arc<Bus>, relay: PathBuf }

#[cfg(feature = "phone-owner")]
impl Place {
    /// The installed layout, the authority on the system bus and the relay beside this binary.
    fn installed() -> Result<Self, Failed> {
        let authority = Arc::new(Bus::system().map_err(|e| format!("system bus: {e:?}"))?);
        Ok(Self { root: layout::INSTALLED_ROOT.into(), authority, relay: relay::binary().map_err(|e| e.to_string())? })
    }
}

/// This process's phone access. Held for a whole start, so a second asker waits for the first one's question about
/// the keys instead of opening its own.
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Running>> { RUNNING.lock().unwrap_or_else(|e| e.into_inner()) }

/// Starts phone access if the user switched it on; returns at once (the work is on its own thread).
#[cfg(feature = "phone-owner")]
pub(crate) fn start(hub: Sender<Msg>, journals: PathBuf) {
    if settings(&settings_path()).listen.is_empty() { return; }
    let spawned = std::thread::Builder::new().name("nova-phone-start".into()).spawn(move || { access(hub, journals); });
    if let Err(e) = spawned { tracing::warn!("phone access not started: {e}"); }
}

/// Phone access brought to what the user's file names now, and how it stands. Blocks while the person answers the
/// question about the owner's keys: for a thread that may wait (the start's own, a client's), never the actor.
#[cfg(feature = "phone-owner")]
pub(crate) fn access(hub: Sender<Msg>, journals: PathBuf) -> Access {
    let wanted = settings(&settings_path()).listen;
    if wanted.is_empty() { return Access::Off; }
    // The lock is held for the whole start: see `RUNNING`.
    match bring(&mut running(), &wanted, || owner(hub, journals, Place::installed()?)) {
        Ok(listening) => Access::Listening { addresses: listening.iter().map(SocketAddr::to_string).collect() },
        Err(why) => {
            tracing::warn!("phone access not started: {why:?}");
            match why { Failed::Declined => Access::Declined, Failed::Other(why) => Access::Failed { why } }
        }
    }
}

/// The owner of `slot`, started by `start` unless it runs, listening on every address of `wanted` it can: the
/// addresses it serves.
fn bring(slot: &mut Option<Running>, wanted: &[SocketAddr], start: impl FnOnce() -> Result<Running, Failed>) -> Result<Vec<SocketAddr>, Failed> {
    // A start that fails leaves the slot empty: the next asker starts anew.
    let started = match slot.take() { Some(running) => running, None => start()? };
    let running = slot.insert(started);
    let mut failed = Vec::new();
    for address in missing(wanted, &running.listening) {
        match listen(&running.owner, &running.relay, address) {
            Ok(()) => running.listening.push(address),
            Err(why) => {
                tracing::warn!("phone: listening on {address}: {why}");
                failed.push(format!("{address}: {why}"));
            }
        }
    }
    if running.listening.is_empty() { return Err(Failed::Other(format!("no address listens ({})", failed.join("; ")))); }
    Ok(running.listening.clone())
}

/// The addresses of `wanted` nobody listens on yet, each once.
fn missing(wanted: &[SocketAddr], listening: &[SocketAddr]) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    for address in wanted {
        if !listening.contains(address) && !out.contains(address) { out.push(*address); }
    }
    out
}

/// What a refused `Declare` means: the person's «no» (or nobody to ask), or anything else with its words.
fn declined(e: Error) -> Failed {
    match e {
        Error::Declined(_) => Failed::Declined,
        e => Failed::Other(format!("declare: {e:?}")),
    }
}

/// The owner of `place` under a declaration that names its keys, fed by the registry; no relay yet.
fn owner(hub: Sender<Msg>, journals: PathBuf, place: Place) -> Result<Running, Failed> {
    let Place { root, authority, relay } = place;
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let keys = Keys::open(&keys::path(&root, uid)).map_err(|e| format!("keys: {e}"))?;
    let transport = Arc::new(Transport::new(&keys.transport).map_err(|e| format!("transport key: {e}"))?);
    let public = keys.response.public();
    let declared = authority.declaration().map_err(|e| format!("declaration: {e:?}"))?;
    if !keys::declared(&declared, &transport.spki, &public) {
        tracing::info!("phone: asking the person at the computer to declare the owner's keys");
        authority.declare(APPLICATION, &transport.spki, &public.public).map_err(declined)?;
    }
    let ledger_dir = layout::ledger(&root, uid);
    // The first start makes the ledger; every later one requires it (a missing ledger then is a refusal, not a reset).
    let first = !ledger_dir.exists();
    let dir = Dir::open(ledger_dir, first).map_err(|e| format!("ledger: {e}"))?;
    let ledger = Ledger::open(dir, first, Fresh::fresh(&mut Random)).map_err(|e| format!("ledger: {e:?}"))?;
    let media_dir = layout::media(&root, uid);
    let media = MediaStore::open(media_dir.clone(), !media_dir.exists()).map_err(|e| format!("media: {e}"))?;
    let owner = Owner::new(Parts { hub, journals, ledger, transport, key: Key(Arc::new(keys.response)), public,
        authority: Some(authority.clone() as Arc<dyn Authority>), media: Some(media),
        desktop: Arc::new(crate::phone::serve::capture::Compositor), profile: Profile::DECISIONS, log: None }).map_err(|e| e.to_string())?;
    let feeding = owner.clone();
    bus::follow(authority, Box::new(move |event| feeding.feed(event).is_ok())).map_err(|e| format!("feed: {e}"))?;
    Ok(Running { owner, relay, listening: Vec::new() })
}

/// One relay on `address`, on a thread of its own that serves its door until it closes; returns once the relay
/// listens, or with why it does not.
fn listen(owner: &Arc<Owner>, binary: &Path, address: SocketAddr) -> Result<(), String> {
    let (tell, told) = mpsc::channel();
    let (owner, binary) = (owner.clone(), binary.to_owned());
    // The relay's cage dies with the thread that started it (`--die-with-parent`): that thread serves its door.
    std::thread::Builder::new().name("nova-phone-relay".into()).spawn(move || {
        let relay = match relay::start(&binary, address) {
            Ok(relay) => relay,
            Err(e) => return drop(tell.send(Err(e.to_string()))),
        };
        let door = match relay.door.try_clone() {
            Ok(door) => door,
            Err(e) => return drop(tell.send(Err(format!("door: {e}")))),
        };
        tracing::info!(address = %relay.address, "phone access listening");
        let _ = tell.send(Ok(()));
        run::serve_here(owner, door);
        drop(relay);
        tracing::info!(%address, "phone access stopped listening");
        // The next asker starts this address again.
        if let Some(running) = running().as_mut() { running.listening.retain(|a| *a != address); }
    }).map_err(|e| e.to_string())?;
    told.recv().map_err(|_| "the relay's thread ended".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::owner::authd_stand::Authd;
    use std::os::unix::fs::PermissionsExt;

    fn at(text: &str) -> SocketAddr { text.parse().unwrap() }

    /// A place of the test's own: a state root in `dir` shaped as the installation makes it (ancestors 0755, the
    /// user's directory 0700), the authority on `bus`, the relay binary of `NOVA_PHONED`.
    fn place(dir: &Path, bus: &Arc<Bus>, relay: &str) -> Place {
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let root = dir.join("state");
        let user = root.join("phone-owner").join(uid.to_string());
        std::fs::create_dir_all(&user).unwrap();
        for (path, mode) in [(root.clone(), 0o755), (root.join("phone-owner"), 0o755), (user, 0o700)] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        Place { root, authority: bus.clone(), relay: relay.into() }
    }

    /// A computer's first pairing (2026-11-23, Настройки → Телефон said «Служба отказала: typed semantics»): the
    /// authority has no declaration of the owner's keys, so it can make no offer — until phone access is brought
    /// up, with no restart of anything. Asked again, nothing starts twice.
    #[test]
    #[ignore = "needs nova-phoned and nova-phone-authd: scripts/check-phone-access"]
    fn a_new_computer_gets_its_code_once_access_is_brought_up_and_nothing_starts_twice() {
        let Ok(relay) = std::env::var("NOVA_PHONED") else { eprintln!("skipped: NOVA_PHONED is not set"); return };
        let dir = crate::journal::tests::scratch();
        let Some(authd) = Authd::start(&dir) else { return };
        let bus = Arc::new(Bus::at(&authd.address).unwrap());
        let offer = || bus.offer(&["p1".to_string()], false, false);
        // The trouble as people met it, in the real authority's own answer: the client's words for it are held to this.
        assert!(matches!(offer(), Err(Error::NoDeclaration(_))), "{:?}", offer());
        let (hub, _inbox) = mpsc::channel();
        let wanted = [at("127.0.0.1:0")];
        let mut slot = None;
        let listening = bring(&mut slot, &wanted, || owner(hub, dir.join("hub"), place(&dir, &bus, &relay))).unwrap();
        assert_eq!(listening, wanted);
        assert!(offer().is_ok(), "the code comes");
        assert_eq!(bring(&mut slot, &wanted, || panic!("the owner runs: it is not started twice")).unwrap(), wanted);
    }

    /// The person's «no» about the keys (or no window to ask in, as at a start before the session is up) leaves
    /// nothing running, and the next asker is asked again instead of waiting for a restart of the service.
    #[test]
    #[ignore = "needs nova-phoned and nova-phone-authd: scripts/check-phone-access"]
    fn a_no_about_the_keys_leaves_nothing_started_and_the_next_asker_starts_anew() {
        let Ok(relay) = std::env::var("NOVA_PHONED") else { eprintln!("skipped: NOVA_PHONED is not set"); return };
        let dir = crate::journal::tests::scratch();
        let Some(authd) = Authd::answering(&dir, "--fake-deny") else { return };
        let bus = Arc::new(Bus::at(&authd.address).unwrap());
        let (hub, _inbox) = mpsc::channel::<Msg>();
        let wanted = [at("127.0.0.1:0")];
        let mut slot = None;
        for _ in 0..2 {
            let start = || owner(hub.clone(), dir.join("hub"), place(&dir, &bus, &relay));
            assert_eq!(bring(&mut slot, &wanted, start).unwrap_err(), Failed::Declined);
            assert!(slot.is_none(), "nothing runs, nothing listens");
        }
        assert!(bus.offer(&["p1".to_string()], false, false).is_err(), "and no code is made under keys nobody allowed");
    }

    #[test]
    fn only_the_addresses_nobody_serves_yet_are_started_each_once() {
        let (home, tail, new) = (at("192.0.2.36:47811"), at("100.64.0.7:47811"), at("192.0.2.128:47811"));
        assert_eq!(missing(&[home, tail], &[]), [home, tail], "the first start: all of them");
        assert!(missing(&[home, tail], &[home, tail]).is_empty(), "asked again: nothing to start");
        assert_eq!(missing(&[home, new, new], &[home, tail]), [new], "an address added to the file, named twice");
    }

    /// The person's «no» in the protected window is told apart from every other refusal: Настройки says to press
    /// the button again instead of showing the authority's words.
    #[test]
    fn a_declaration_the_person_did_not_allow_is_not_a_failure_of_the_service() {
        assert_eq!(declined(Error::Declined("refused by the person".into())), Failed::Declined);
        assert!(matches!(declined(Error::Busy("too many questions open".into())), Failed::Other(why) if why.contains("too many")));
        assert!(matches!(declined(Error::Refused("declaration generation not above the one in force".into())), Failed::Other(_)));
        assert!(matches!(declined(Error::Missing("no bus".into())), Failed::Other(_)));
    }
}
