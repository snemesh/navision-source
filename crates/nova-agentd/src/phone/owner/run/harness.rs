// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test-only harness of the stand: the real relay process with the owner on its door, the Hub's World fake, the
//! production ledger in an isolated root shaped as the installation, the registry feed driven by the test, and the
//! client's way in (TCP to the relay, then TLS 1.3 over it). Nothing here is production.
use super::{End, Key, Owner, Parts};
use crate::phone::owner::{bus::{self, Bus}, pair::Authority};
use crate::phone::{d1_fixture::{keys, serve::pipe, tests::Runtime, FixtureOwner}, owner::{tls::Transport, tls_client::{config, transport_key, Phone}},
    owner::{admission::Profile, composed_tests::{relay, Relay}, delivery::Ledger, delivery_store::Dir,
        feed::{Change, Event}, guard::Incarnations, layout, ports::{Fresh, Registration}}};
use nova_phone::app::{client, Binding, Target};
use std::{io, net::TcpStream, os::unix::{fs::PermissionsExt, net::UnixStream}, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering},
    mpsc, Arc}, time::Duration};

/// A guard against a hang, not a deadline of the behaviour: every exchange below answers in milliseconds.
pub(super) const HANG: Duration = Duration::from_secs(60);
/// The granted projects of the registered test device (the D1 Runtime's A and B; X is never granted).
pub(super) const GRANTED: [&str; 2] = ["signed-project", "signed-project-B"];

pub(super) struct Stand {
    pub r: Runtime,
    pub owner: Arc<Owner>,
    pub relay: Relay,
    log: mpsc::Receiver<(u64, End)>,
    generation: AtomicU64,
}

/// The registration of the public test device, as the authority would state it: Say granted, and Decide granted with a
/// decision key too — so that only profile 1 stands between the device and a decision.
pub(super) fn registration(grant: u64) -> Registration {
    Registration { binding: keys::binding(), request: keys::public(false), decision: Some(keys::decision()), grant,
        projects: GRANTED.iter().map(|p| p.to_string()).collect(), say: true, decide: true }
}

/// An isolated ledger root shaped as the installation makes it (ancestors 0755, the user's directory 0700).
fn ledger_root(root: &Path) -> io::Result<PathBuf> {
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let path = layout::ledger(root, uid);
    let user = path.parent().ok_or_else(|| io::Error::other("layout"))?;
    std::fs::create_dir_all(user)?;
    for (dir, mode) in [(root, 0o755), (&root.join("phone-owner"), 0o755), (user, 0o700)] {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(path)
}

impl Stand {
    /// The stand on the real relay (`NOVA_PHONED`); `None` (skipped, printed) when the binary is not given.
    /// The fake agent answers every Say «echo: <text>».
    pub fn start(profile: Profile) -> Option<Self> { Self::start_in(crate::journal::tests::scratch(), profile, true) }
    /// The fake agent never answers: the Runtime's pending question stays pending (an echo would end its turn).
    pub fn quiet(profile: Profile) -> Option<Self> { Self::start_in(crate::journal::tests::scratch(), profile, false) }

    /// The same in `dir` (the Hub's state, the ledger root); the relay listens on 127.0.0.1, a port of the kernel's choice.
    pub fn start_in(dir: PathBuf, profile: Profile, echo: bool) -> Option<Self> { Self::start_with(dir, profile, echo, None) }

    /// The same with the root authority on a bus (`Bus::at`): the owner's keys are declared there, pairing connections
    /// are carried to it, and the registry comes from its feed (`bus::follow`), as `start::owner` composes them.
    pub fn start_with(dir: PathBuf, profile: Profile, echo: bool, authority: Option<Arc<Bus>>) -> Option<Self> {
        let (door, relay_end) = UnixStream::pair().unwrap();
        let relay = relay(relay_end, &[])?;
        let r = Runtime::start_with(dir.join("hub"), true, None, echo);
        // The walk refuses a group-writable ancestor (umask 002 here): the stand's own folder is made 0755 like the layout's.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = dir.join("state");
        let ledger = Ledger::open(Dir::open(ledger_root(&root).unwrap(), true).unwrap(), true, Fresh::fresh(&mut super::Random)).unwrap();
        let (log, ended) = mpsc::channel();
        let transport = Arc::new(Transport::new(&transport_key()).unwrap());
        let owner = Owner::new(Parts { hub: r.gateway.hub.clone(), journals: dir.join("hub"), ledger, transport, key: Key(Arc::new(FixtureOwner)),
            public: keys::public(true), authority: authority.clone().map(|a| a as Arc<dyn Authority>), profile, log: Some(log),
            media: Some(crate::phone::serve::media_store::MediaStore::open(dir.join("media"), true).unwrap()),
            desktop: Arc::new(crate::phone::serve::capture::Stage { windows: Ok(vec![crate::phone::serve::capture::Window { id: 5,
                title: "cargo test".into(), app: "nova-term".into(), active: true }]), desk: false,
                png: crate::phone::serve::capture::Stage::png() }) }).unwrap();
        super::serve(owner.clone(), door).unwrap();
        match authority {
            Some(bus) => {
                bus.declare(1, &owner.transport.spki, &keys::public(true).public).expect("the authority declared the owner's keys");
                let feeding = owner.clone();
                bus::follow(bus, Box::new(move |event| feeding.feed(event).is_ok())).unwrap();
            }
            None => owner.feed(Event::Snapshot { generation: 1, declaration: keys::declaration(), registrations: vec![registration(1)],
                tombstones: vec![] }).unwrap(),
        }
        Some(Self { r, owner, relay, log: ended, generation: AtomicU64::new(1) })
    }

    /// One fresh connection: TCP to the relay, TLS 1.3 from the client's pins (a valid one unless `pins` is given).
    pub fn open_with(&self, pins: Arc<rustls::ClientConfig>) -> io::Result<Phone> {
        let tcp = TcpStream::connect(("127.0.0.1", self.relay.port))?;
        let (mine, copier) = UnixStream::pair()?;
        mine.set_read_timeout(Some(HANG))?;
        pipe(tcp, copier)?;
        Phone::open(mine, pins)
    }
    pub fn open(&self) -> io::Result<Phone> { self.open_with(config(self.owner.transport.spki, nova_phone::transport::ALPN)) }
    /// A client pinning another transport key: the owner's certificate is refused.
    pub fn wrong_pin() -> Arc<rustls::ClientConfig> { config([7; 32], nova_phone::transport::ALPN) }

    pub fn device(&self) -> client::Device { keys::pinned(1) }
    /// A device the registry has never seen: same keys, another device id.
    pub fn stranger(&self) -> client::Device {
        let binding = Binding { device: keys::id(0x77), ..keys::binding() };
        client::Device::pinned(binding, 1, &keys::authority_public(), &keys::signed_declaration(1), None).unwrap().0
    }

    /// Session `n` of the Runtime (0, 2, 3: project A; 1: B; 4: X) as the stand names it.
    pub fn target(&self, n: usize) -> Target {
        let session = self.r.sessions[n];
        let project = match n { 1 => GRANTED[1], 4 => "signed-project-X", _ => GRANTED[0] };
        let created = self.created(session);
        Target { session, project: project.into(), incarnation: self.owner.incarnation.incarnation(session, created) }
    }
    /// Any session of the Runtime (its dispatcher too) in `project`.
    pub fn target_of(&self, session: u64, project: &str) -> Target {
        Target { session, project: project.into(), incarnation: self.owner.incarnation.incarnation(session, self.created(session)) }
    }
    fn created(&self, session: u64) -> i64 {
        let (tx, rx) = mpsc::channel();
        self.r.gateway.on_hub(move |hub| { let _ = tx.send(hub.phone_created(session)); Ok(()) }).unwrap();
        rx.recv().unwrap().expect("a session of the Runtime")
    }
    /// Journals one user entry on session `n` through the Hub's slot broadcast.
    pub fn record(&self, n: usize, text: &str) {
        let (id, text) = (self.r.sessions[n], text.to_string());
        self.r.gateway.on_hub(move |hub| if hub.phone_test_record(id, &text) { Ok(()) } else { Err("no session".into()) }).unwrap();
    }

    /// The next update of the feed through the production `Cutoff`.
    pub fn update(&self, change: Change) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.owner.feed(Event::Update { generation, change }).unwrap();
        generation
    }
    pub fn revoke(&self) -> u64 { self.update(Change::Tombstone(keys::binding())) }

    /// How the owner ended the next connection.
    pub fn ended(&self) -> End { self.log.recv_timeout(HANG).expect("the owner ended a connection").1 }
    /// How the owner ended the next connection, if one ends within `wait`.
    pub fn ended_within(&self, wait: Duration) -> Option<End> { self.log.recv_timeout(wait).ok().map(|(_, end)| end) }
    /// The acknowledged generations, each with the live streams left at that moment.
    pub fn acks(&self) -> Vec<(u64, usize)> { self.owner.acks.done.lock().unwrap().clone() }
}
