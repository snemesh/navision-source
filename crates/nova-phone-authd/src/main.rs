// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-phone-authd`: the phone's registration authority as a root service. D-Bus starts it on the first call to
//! `org.novaos.Phone1` on the system bus (`session/org.novaos.Phone1.service`, `nova-phone-authd.service`); it
//! holds the state directory (`/var/lib/novaos/phone`, root, 0700) for its life and ends after [`IDLE`] with no
//! call, no open question and no subscribed owner. docs/phone/b2-authd-adapters.md has the design and the install.
//! Asked to `Retire` (a newer program is installed), it ends with [`RETIRED`] once no call, question or pairing is in
//! progress, and systemd starts the new one.
//!
//! - `nova-phone-authd init --owner UID [--state DIR]`: makes the state (directory, root key, empty registry, owner);
//! - `nova-phone-authd [--state DIR] [--session] [--fake-allow | --fake-deny | --fake-hold]`: serves. `--session` serves the
//!   session bus, and only there `--fake-*` answers in place of a person (`--fake-hold`: never, until the question
//!   is taken back): for trying it without root or polkit.
mod service;

use service::{ask, Event, Load, Phone};
#[cfg(test)]
use service::Busy;
use nova_phone_authd::{Kernel, Limits, Pairings, SystemClock, Clock};
use nova_phone_feed::bus;
use std::{path::PathBuf, sync::{mpsc, Arc}, time::Duration};
use zbus::blocking::connection;

/// The service ends after this long with nothing to do and nobody subscribed: as `nova-rootd`, a few seconds cover a
/// pairing's next call (the phone answers at once) without keeping root's process for nothing.
const IDLE: Duration = Duration::from_secs(10);
const STATE: &str = "/var/lib/novaos/phone";
/// The exit status of a service that made way for a newer program (`Retire`): the unit starts it again at once on
/// this status alone (`RestartForceExitStatus` in `session/nova-phone-authd.service`), so whoever follows the feed
/// finds the authority back without calling it. sysexits' EX_TEMPFAIL: nothing else here ends with it.
pub(crate) const RETIRED: i32 = 75;

struct Args { init: bool, owner: Option<u32>, state: PathBuf, session: bool, fake: Option<bool>, hold: bool }

fn args() -> Result<Args, String> {
    let mut args = Args { init: false, owner: None, state: PathBuf::from(STATE), session: false, fake: None, hold: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "init" => args.init = true,
            "--owner" => args.owner = Some(it.next().and_then(|v| v.parse().ok()).ok_or("--owner takes a uid")?),
            "--state" => args.state = it.next().map(PathBuf::from).ok_or("--state takes a directory")?,
            "--session" => args.session = true,
            "--fake-allow" => args.fake = Some(true),
            "--fake-deny" => args.fake = Some(false),
            "--fake-hold" => args.hold = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    // Fail closed: a stand-in for the person never answers for the real state on the system bus.
    if (args.fake.is_some() || args.hold) && !args.session { return Err("--fake-allow/--fake-deny/--fake-hold only with --session".into()); }
    Ok(args)
}

fn main() {
    // Never with a library preloaded into it: it holds the computer's identity key.
    nova_envguard::guard("nova-phone-authd");
    nova_panic::install_default();
    nova_log::init(nova_log::SERVICE, "nova_phone_authd=info");
    let args = args().unwrap_or_else(|why| {
        eprintln!("nova-phone-authd: {why}");
        std::process::exit(2);
    });
    if args.init {
        let Some(owner) = args.owner else {
            eprintln!("nova-phone-authd: init needs --owner UID");
            std::process::exit(2);
        };
        let made = nova_phone_authd::init(&args.state, SystemClock).and_then(|(_, mut registry)| registry.set_owner(owner));
        if let Err(why) = made {
            eprintln!("nova-phone-authd: init of {}: {why}", args.state.display());
            std::process::exit(1);
        }
        return;
    }
    let (key, registry) = nova_phone_authd::open(&args.state, SystemClock).unwrap_or_else(|why| {
        tracing::error!(why, state = %args.state.display(), "cannot open the authority's state");
        std::process::exit(1);
    });
    let owner = registry.owner().unwrap_or_else(|why| {
        tracing::error!(why, "no owner user");
        std::process::exit(1);
    });
    let asker: Arc<dyn ask::Ask> = match args.fake {
        _ if args.hold => Arc::new(ask::Held::default()),
        Some(allow) => Arc::new(ask::Fixed(allow)),
        // A question may take the person as long as they like: no limit on the call to polkit.
        None => match connection::Builder::system().and_then(|b| b.method_timeout(Duration::from_secs(u64::from(u32::MAX))).build()) {
            Ok(system) => Arc::new(ask::Polkit(system)),
            Err(err) => {
                tracing::error!(%err, "no system bus");
                std::process::exit(1);
            }
        },
    };
    let core = Pairings::new(key, registry, Kernel, Limits::default(), SystemClock.now());
    // Fail closed: a registry poisoned by the expiry at start (the write failed) serves nothing.
    if core.registry().broken() {
        tracing::error!("the registry could not store its expiry at start; not serving");
        std::process::exit(1);
    }
    let (events, heard) = mpsc::channel();
    let load = Arc::new(Load::default());
    let phone = Phone::new(core, asker, owner, load.clone(), events);
    let pairings = phone.core();
    // A retiring service waits out a pairing in progress: its offer and its registration end by themselves.
    let open = move || {
        let until = pairings.lock().unwrap_or_else(|e| e.into_inner()).open_until(SystemClock.now())?;
        Some(Duration::from_secs(until.saturating_sub(SystemClock.now())))
    };
    let builder = if args.session { connection::Builder::session() } else { connection::Builder::system() };
    let conn = match builder.and_then(|b| b.name(bus::NAME)).and_then(|b| b.serve_at(bus::PATH, phone)).and_then(|b| b.build()) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::error!(%err, name = bus::NAME, "cannot serve on the bus");
            std::process::exit(1);
        }
    };
    tracing::info!(session = args.session, fake = ?args.fake, owner, "serving {}", bus::NAME);
    wait_idle(&heard, &load, IDLE, &open);
    if load.retiring() {
        // The name goes with the process: systemd ends a D-Bus service that gave its name up, and one it ended
        // itself it would not start again.
        tracing::info!("nothing in progress: making way for the newer program");
        std::process::exit(RETIRED);
    }
    // Calls that came in while the name went are let finish.
    if let Err(err) = conn.release_name(bus::NAME) { tracing::warn!(%err, "cannot give up the bus name"); }
    wait_idle(&heard, &load, IDLE, &open);
    tracing::info!("idle, stopping");
    std::process::exit(0);
}

/// Sleeps until nothing happened for `idle` ([`IDLE`]) while idle; while busy or subscribed it waits for events
/// without a timer: the end of a call ([`Event::Done`]) or of a subscriber ([`Event::Gone`]) wakes it to look again.
/// A retiring service ([`Load::retiring`]) also sleeps through what `open` says a pairing in progress still has
/// to live: one timer set for that moment, and any call before it starts the count again.
fn wait_idle(heard: &mpsc::Receiver<Event>, load: &Load, idle: Duration, open: &dyn Fn() -> Option<Duration>) {
    // How long to sleep before the service may end; `None` while something keeps it and only an event can change that.
    let rest = || {
        if !load.idle() { return None; }
        let pairing = if load.retiring() { open() } else { None };
        Some(pairing.map_or(idle, |left| left.max(idle)))
    };
    loop {
        let event = match rest() {
            Some(sleep) => heard.recv_timeout(sleep),
            None => heard.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match event {
            Ok(_) => {}
            // Slept through it with nothing left open: done. A pairing that outlived the sleep (its registration
            // came meanwhile without a call seen here) is slept through again.
            Err(mpsc::RecvTimeoutError::Timeout) if rest().is_some_and(|left| left <= idle) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The main thread heard a call and waits without a timer while it is in progress; the end of the call wakes
    /// it, and the service ends after its idle time. Before, the end told nothing and the root service stayed up
    /// until some unrelated call came.
    #[test]
    fn the_service_ends_after_idle_once_the_last_call_finished() {
        let (events, heard) = mpsc::channel();
        let load = Arc::new(Load::default());
        let call = Busy::begin(&load, &events, 16).expect("the first call");
        let (done, finished) = mpsc::channel();
        let watched = load.clone();
        std::thread::spawn(move || {
            wait_idle(&heard, &watched, Duration::from_millis(50), &|| None);
            let _ = done.send(());
        });
        // Lets the watcher reach its timerless recv; too short only makes the test easier to pass.
        std::thread::sleep(Duration::from_millis(200)); // not a wait: staging, the result is waited for below
        drop(call);
        // `events` lives on, as the service's own sender does: only the call's end can wake the watcher.
        assert!(finished.recv_timeout(Duration::from_secs(30)).is_ok(), "the service did not end after its last call");
        drop(events);
    }

    /// #1887: «Служба отказала: too many offers» told nobody how long to wait.
    #[test]
    fn a_full_house_says_when_a_new_code_can_be_made_and_other_refusals_stay_as_they_are() {
        let said = |e: service::PhoneError| match e { service::PhoneError::Refused(why) => why, other => panic!("{other:?}") };
        assert_eq!(said(service::no_offer("too many offers", Some(1_000_137), 1_000_000)), "too many offers: free in 137 s");
        assert_eq!(said(service::no_offer("too many offers", Some(999), 1_000_000)), "too many offers: free in 0 s");
        assert_eq!(said(service::no_offer("projects not valid", Some(1_000_137), 1_000_000)), "projects not valid");
        assert_eq!(said(service::no_offer("too many offers", None, 1_000_000)), "too many offers");
    }

    /// A subscribed owner keeps the service up for weeks (build-node, #2450: a newer program never started). Asked to
    /// retire, it ends although the owner still follows — but only after the call in progress and the pairing's
    /// offer have ended.
    #[test]
    fn a_retiring_service_ends_under_a_subscriber_once_the_call_and_the_pairing_are_over() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (events, heard) = mpsc::channel();
        let load = Arc::new(Load::default());
        load.subscribers.lock().unwrap().insert(":1.7".into());
        let call = Busy::begin(&load, &events, 16).expect("a call");
        let pairing = Arc::new(AtomicBool::new(true));
        let (done, finished) = mpsc::channel();
        let (watched, offered) = (load.clone(), pairing.clone());
        std::thread::spawn(move || {
            // An offer alive: it has a while to live, far past the idle time.
            let open = move || offered.load(Ordering::SeqCst).then_some(Duration::from_millis(300));
            wait_idle(&heard, &watched, Duration::from_millis(50), &open);
            let _ = done.send(());
        });
        load.retiring.store(true, Ordering::SeqCst);
        events.send(Event::Call).unwrap();
        assert!(finished.recv_timeout(Duration::from_millis(400)).is_err(), "it ended under a call in progress");
        drop(call);
        assert!(finished.recv_timeout(Duration::from_millis(200)).is_err(), "it ended under a pairing in progress");
        pairing.store(false, Ordering::SeqCst);
        assert!(finished.recv_timeout(Duration::from_secs(30)).is_ok(), "it did not end once nothing was in progress");
        assert!(load.subscribers.lock().unwrap().contains(":1.7"), "the owner still follows");
    }

    #[test]
    fn a_call_tells_of_its_start_and_its_end_and_a_full_house_of_neither() {
        let (events, heard) = mpsc::channel();
        let load = Arc::new(Load::default());
        let call = Busy::begin(&load, &events, 1).expect("the first call");
        assert!(Busy::begin(&load, &events, 1).is_none(), "one at most");
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [Event::Call]);
        assert!(!load.idle());
        drop(call);
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [Event::Done]);
        assert!(load.idle());
    }
}
