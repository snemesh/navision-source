// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The descriptor budget at its peak, counted exactly: an owner that stops
//! taking connections (a test `Door` that holds one end in `hand`), a full
//! table and every owner end the relay may hold, then new connections that
//! must be refused without anything made for them.
//!
//! Each count runs in a process of its own (this test binary again, one test,
//! one thread), so no neighbouring test opens a descriptor in between: the
//! count is the relay's state, not a sample. The one descriptor never counted
//! here — a TCP connection accepted while the relay refuses it — exists only
//! inside `carry` on the single accept thread (dropped before the next accept),
//! so it adds exactly one; `docs/phone/b2-relay.md` says which part is proved how.

use super::*;
use std::{
    io::Read,
    process::Command,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    time::Duration,
};

const STEP: Duration = Duration::from_secs(20);
const CHILD: &str = "NOVA_RELAY_PEAK_CHILD";
/// How long the test door keeps the relay from counting an end the owner already has: long enough for the accept
/// thread to take every connection a test makes meanwhile. Nothing waits for this time to pass — the tests wait
/// for the relay's state — so a slow machine only makes the window wider.
const HANDED_NOT_COUNTED: Duration = Duration::from_millis(30);

/// Whether the owner takes its ends; `hand` waits while it does not.
#[derive(Default)]
struct Gate {
    state: Mutex<(bool, bool)>, // (stalled, stopped)
    cv: Condvar,
}

impl Gate {
    fn set(&self, stalled: Option<bool>, stopped: Option<bool>) {
        let mut s = self.state.lock().unwrap();
        s.0 = stalled.unwrap_or(s.0);
        s.1 = stopped.unwrap_or(s.1);
        self.cv.notify_all();
    }
}

/// A door without descriptors of its own: ends go to the test over a channel.
struct TestDoor {
    gate: Arc<Gate>,
    got: Sender<(Id, UnixStream)>,
    holding: Sender<Id>,
    stop_events: SyncSender<Option<Event>>,
}

impl Door for TestDoor {
    fn hand(&mut self, id: Id, end: UnixStream) -> io::Result<()> {
        let mut s = self.gate.state.lock().unwrap();
        if s.0 {
            let _ = self.holding.send(id);
        }
        while s.0 && !s.1 {
            s = self.gate.cv.wait(s).unwrap();
        }
        if s.1 {
            return Err(io::Error::other("stopped"));
        }
        let _ = self.got.send((id, end));
        drop(s);
        // The owner has the end, the relay has not counted it handed yet (it does when `hand` returns). A loaded
        // machine opens this window by itself (#2035); the door holds it open so that a test which takes «the owner
        // got it» for «the relay counted it» fails every time, not once in a hundred.
        std::thread::sleep(HANDED_NOT_COUNTED);
        Ok(())
    }

    fn stopper(&self) -> io::Result<Box<dyn Fn() + Send + Sync>> {
        let (gate, events) = (self.gate.clone(), self.stop_events.clone());
        Ok(Box::new(move || {
            gate.set(None, Some(true));
            let _ = events.try_send(None);
        }))
    }
}

/// The owner's words; `None` (or the sender gone) ends them.
struct TestEvents(Receiver<Option<Event>>);

impl Events for TestEvents {
    fn next(&mut self) -> Option<Event> {
        self.0.recv().ok().flatten()
    }
}

struct Relay {
    addr: std::net::SocketAddr,
    gate: Arc<Gate>,
    got: Receiver<(Id, UnixStream)>,
    holding: Receiver<Id>,
    events: SyncSender<Option<Event>>,
    serve: std::thread::JoinHandle<io::Result<()>>,
}

impl Relay {
    fn start(limits: Limits) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let gate = Arc::new(Gate::default());
        let (got_tx, got) = mpsc::channel();
        let (holding_tx, holding) = mpsc::channel();
        // A rendezvous: a send returns once the reader took it, so the event
        // before it was handled.
        let (events, events_rx) = mpsc::sync_channel(0);
        let door = TestDoor { gate: gate.clone(), got: got_tx, holding: holding_tx, stop_events: events.clone() };
        let serve = std::thread::spawn(move || serve(listener, door, TestEvents(events_rx), limits, spawn_thread, Box::new(|| ())));
        Self { addr, gate, got, holding, events, serve }
    }

    fn connect(&self) -> TcpStream {
        let tcp = TcpStream::connect(self.addr).unwrap();
        tcp.set_read_timeout(Some(STEP)).unwrap();
        tcp
    }

    /// `n` connections carried to the owner and admitted (the relay has
    /// handled every admission when this returns).
    fn admitted(&self, n: usize) -> Vec<(TcpStream, UnixStream)> {
        let carried: Vec<_> = (0..n)
            .map(|_| {
                let client = self.connect();
                let (id, end) = self.got.recv_timeout(STEP).expect("the owner got it");
                self.events.send(Some(Event::Admitted(id))).unwrap();
                (client, end)
            })
            .collect();
        self.events.send(Some(Event::Unknown(0))).unwrap();
        carried
    }

    fn stop(self) {
        // Fails only when the reader already ended.
        let _ = self.events.send(None);
        self.gate.set(None, Some(true));
        let _ = self.serve.join().unwrap();
    }
}

/// Refused: the relay closed it at once (EOF), with no read timeout reached.
fn refused(mut tcp: TcpStream) -> bool {
    match tcp.read(&mut [0; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() == io::ErrorKind::ConnectionReset,
    }
}

fn fds() -> usize {
    // The directory's own descriptor is in every count alike.
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

/// Every open descriptor with what it is, for the message of a count that is off: it names the one too many.
fn open_fds() -> String {
    let mut all: Vec<(u32, String)> = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, std::fs::read_link(e.path()).ok()?.display().to_string())))
        .collect();
    all.sort();
    all.iter().map(|(fd, what)| format!("{fd}: {what}")).collect::<Vec<_>>().join("\n")
}

/// Waits for the count the state settles at (the reaper releases cut
/// connections on its own thread); fails with the last count after `STEP`.
fn settles_at(want: usize) -> usize {
    let started = Instant::now();
    loop {
        let n = fds();
        if n == want || started.elapsed() > STEP {
            return n;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Run one `#[ignore]` test below in a fresh process of this binary.
fn in_own_process(name: &str) {
    let test = format!("relay::peak_tests::{name}");
    let out = Command::new(std::env::current_exe().unwrap())
        .args([test.as_str(), "--exact", "--ignored", "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("1 passed"), "{test}:\n{text}");
}

const T: usize = 6;
const P: usize = 3;

#[test]
fn full_table_and_every_owner_end_is_the_exact_peak() {
    in_own_process("peak_full_table");
}

#[test]
fn ends_of_cut_connections_still_count_until_the_writer_drops_them() {
    in_own_process("peak_lingering_ends");
}

/// T − P admitted connections, then the owner stops taking ends and P more
/// arrive: one in the writer's hands, the rest queued. The table is full and
/// so are the owner ends: the relay holds exactly 2·T + P, and the next
/// connection is closed with nothing made for it.
#[test]
#[ignore = "run in a process of its own by full_table_and_every_owner_end_is_the_exact_peak"]
fn peak_full_table() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let base = fds();
    let r = Relay::start(Limits { total: T, unauthenticated: P, handshake: STEP });
    let admitted = r.admitted(T - P);
    r.gate.set(Some(true), None);
    // The first of them alone. The writer comes for its end only after it counted the last admitted one as handed:
    // until then that end still takes one of the P places (`Book::unhanded`), and with all P connections made at
    // once the relay rightly refused the last of them and took the one meant to be refused (#2035, #2036).
    let mut pending = vec![r.connect()];
    r.holding.recv_timeout(STEP).expect("the writer holds an end");
    pending.extend((1..P).map(|_| r.connect()));
    // One accept thread, first come first served: once this one is refused,
    // the P before it were taken.
    assert!(refused(r.connect()), "a connection beyond the full table and owner ends is refused");
    // The listener, then the test's clients and owner ends.
    let held = 1 + admitted.len() * 2 + pending.len();
    let relay_side = fds() - base - held;
    assert_eq!(relay_side, 2 * T + P, "2 per connection in the table + every owner end not yet handed; open now:\n{}", open_fds());
    r.gate.set(Some(false), None);
    for _ in 0..P {
        r.got.recv_timeout(STEP).expect("the owner takes the rest");
    }
    drop((admitted, pending));
    r.stop();
    assert_eq!(settles_at(base), base, "everything is closed after the relay ends");
}

/// The owner stops taking ends; P connections are cut at their deadline while
/// their ends wait (one in the writer's hands, the rest queued). Their permits
/// come back, but the ends stay until the writer drops them: new connections
/// are refused meanwhile, and the relay holds exactly those P ends. Without
/// `Book::unhanded` each new connection would add an end and two descriptors.
#[test]
#[ignore = "run in a process of its own by ends_of_cut_connections_still_count_until_the_writer_drops_them"]
fn peak_lingering_ends() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let base = fds();
    let r = Relay::start(Limits { total: T, unauthenticated: P, handshake: Duration::from_millis(300) });
    r.gate.set(Some(true), None);
    let pending: Vec<TcpStream> = (0..P).map(|_| r.connect()).collect();
    r.holding.recv_timeout(STEP).expect("the writer holds an end");
    assert!(pending.into_iter().all(refused), "cut at the deadline");
    assert_eq!(settles_at(base + 1 + P), base + 1 + P, "cut connections released; their P ends remain");
    for _ in 0..2 * T {
        assert!(refused(r.connect()), "no room for one more owner end");
    }
    assert_eq!(fds(), base + 1 + P, "nothing was made for the refused ones");
    r.gate.set(Some(false), None);
    // The held end goes to the owner (its connection is cut); the queued ones are dropped.
    drop(r.got.recv_timeout(STEP).expect("the held end is handed"));
    assert_eq!(settles_at(base + 1), base + 1, "the queued ends of cut connections are dropped, unhanded");
    let started = Instant::now();
    let (client, end) = loop {
        assert!(started.elapsed() < STEP, "room for owner ends never came back");
        let client = r.connect();
        if let Ok((_, end)) = r.got.recv_timeout(Duration::from_millis(200)) {
            break (client, end);
        }
    };
    drop((client, end));
    r.stop();
    assert_eq!(settles_at(base), base, "everything is closed after the relay ends");
}
