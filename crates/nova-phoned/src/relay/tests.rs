// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The relay in one process: real loopback TCP, a test owner on the door.

use super::*;
use std::{
    io::{Read, Write},
    sync::{atomic::AtomicUsize, mpsc},
    thread::JoinHandle,
    time::Duration,
};

/// Every wait here is on a local socket that answers at once; the limit only
/// turns a hang into a failure under a loaded build.
const STEP: Duration = Duration::from_secs(20);

struct Stand {
    addr: std::net::SocketAddr,
    /// Connections the owner received: id and its end.
    owner_got: mpsc::Receiver<(Id, UnixStream)>,
    /// The owner's side of the door.
    owner: Option<UnixStream>,
    relay: JoinHandle<io::Result<()>>,
}

struct Options {
    limits: Limits,
    door_limit: Duration,
    spawn: Spawn,
    /// The owner reads its door (false: a stalled owner).
    reads: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { limits: Limits::default(), door_limit: door::DOOR_SEND_LIMIT, spawn: spawn_thread, reads: true }
    }
}

fn stand(limits: Limits) -> Stand {
    stand_with(Options { limits, ..Options::default() })
}

fn stand_with(o: Options) -> Stand {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (relay_end, owner) = UnixStream::pair().unwrap();
    if !o.reads {
        // The smallest buffer the kernel allows: a stalled owner fills it soon.
        let size: libc::c_int = 1;
        // SAFETY: an int option on a socket this test owns.
        unsafe { libc::setsockopt(relay_end.as_raw_fd(), libc::SOL_SOCKET, libc::SO_SNDBUF, (&raw const size).cast(), 4) };
    }
    let (door, events) = door::ScmDoor::split(relay_end, o.door_limit).unwrap();
    let relay = std::thread::spawn(move || serve(listener, door, events, o.limits, o.spawn, Box::new(|| ())));
    let (tx, owner_got) = mpsc::channel();
    let reader = owner.try_clone().unwrap();
    if o.reads {
        std::thread::spawn(move || loop {
            let mut record = [0; door::RECORD];
            match nova_keep::fds::recv_fd(&reader, &mut record) {
                Ok((door::RECORD, Some(fd))) => {
                    assert_eq!(record[0], door::CONNECTION);
                    let id = Id::from_be_bytes(record[1..].try_into().unwrap());
                    if tx.send((id, UnixStream::from(fd))).is_err() {
                        return;
                    }
                }
                _ => return,
            }
        });
    }
    Stand { addr, owner_got, owner: Some(owner), relay }
}

impl Stand {
    fn connect(&self) -> TcpStream {
        let tcp = TcpStream::connect(self.addr).unwrap();
        tcp.set_read_timeout(Some(STEP)).unwrap();
        tcp
    }

    fn received(&self) -> (Id, UnixStream) {
        let (id, end) = self.owner_got.recv_timeout(STEP).expect("owner got the connection");
        end.set_read_timeout(Some(STEP)).unwrap();
        (id, end)
    }

    fn admit(&mut self, id: Id) {
        self.owner.as_mut().unwrap().write_all(&door::encode(door::ADMITTED, id)).unwrap();
    }

    /// A connection the relay carried to the owner, retried while a freed
    /// slot is still on its way (the door and the copy threads are
    /// asynchronous). Client and owner end are paired by a tag the client
    /// sends first, so a late end of an abandoned try is never mistaken for it.
    fn carried(&self) -> (TcpStream, Id, UnixStream) {
        static TAGS: AtomicUsize = AtomicUsize::new(1);
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < STEP, "the slot was never freed");
            let mut client = self.connect();
            let tag = TAGS.fetch_add(1, Ordering::SeqCst).to_be_bytes();
            if client.write_all(&tag).is_err() {
                continue;
            }
            let tried = Instant::now();
            while let Some(left) = Duration::from_millis(300).checked_sub(tried.elapsed()) {
                let Ok((id, mut end)) = self.owner_got.recv_timeout(left) else { break };
                end.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
                let mut got = [0; 8];
                if end.read_exact(&mut got).is_ok() && got == tag {
                    end.set_read_timeout(Some(STEP)).unwrap();
                    return (client, id, end);
                }
            }
        }
    }

    fn close_door(mut self, how: Shutdown) -> io::Result<()> {
        if let Some(owner) = self.owner.take() {
            owner.shutdown(how).unwrap();
        }
        self.relay.join().unwrap()
    }
}

/// The peer closed: EOF, or a reset. A read timeout is NOT a close.
fn closed(mut s: impl Read) -> bool {
    let mut byte = [0; 1];
    match s.read(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe),
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

#[test]
fn bytes_pass_unchanged_both_ways_with_half_close() {
    let s = stand(Limits::default());
    let mut client = s.connect();
    let (_, mut owner) = s.received();
    let (up, down) = (pattern(300_000, 7), pattern(200_000, 99));
    let (mut c, sent) = (client.try_clone().unwrap(), up.clone());
    let writer = std::thread::spawn(move || {
        c.write_all(&sent).unwrap();
        c.shutdown(Shutdown::Write).unwrap();
    });
    let mut got = Vec::new();
    owner.read_to_end(&mut got).unwrap();
    assert_eq!(got, up, "client → owner unchanged, then the client's end of stream");
    writer.join().unwrap();
    owner.write_all(&down).unwrap();
    owner.shutdown(Shutdown::Write).unwrap();
    let mut back = Vec::new();
    client.read_to_end(&mut back).unwrap();
    assert_eq!(back, down, "owner → client unchanged after the client half-closed");
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn overflow_closes_at_once_and_the_owner_never_sees_it() {
    let limits = Limits { total: 2, unauthenticated: 1, handshake: STEP };
    let mut s = stand(limits);
    let _first = s.connect();
    let (id, _end) = s.received();
    let second = s.connect();
    assert!(closed(second), "a second unauthenticated connection is closed");
    s.admit(id);
    let (_third, _, _end3) = s.carried();
    let fourth = s.connect();
    assert!(closed(fourth), "total limit");
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn unadmitted_connection_is_cut_at_the_deadline_admitted_one_stays() {
    let limits = Limits { total: 4, unauthenticated: 4, handshake: Duration::from_millis(300) };
    let mut s = stand(limits);
    let mut kept = s.connect();
    let (kept_id, mut kept_end) = s.received();
    s.admit(kept_id);
    let idle = s.connect();
    let (_, idle_end) = s.received();
    let started = Instant::now();
    assert!(closed(idle), "idle unauthenticated client is closed");
    assert!(closed(idle_end), "and the owner's end too");
    assert!(started.elapsed() >= Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(400));
    kept.write_all(b"still here").unwrap();
    let mut got = [0; 10];
    kept_end.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"still here");
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn closing_the_door_closes_clients_and_ends_the_relay() {
    let s = stand(Limits::default());
    let a = s.connect();
    let _ = s.received();
    let b = s.connect();
    let _ = s.received();
    s.close_door(Shutdown::Both).unwrap();
    assert!(closed(a) && closed(b));
}

#[test]
fn owner_refusal_is_a_closed_connection() {
    let s = stand(Limits::default());
    let client = s.connect();
    let (_, end) = s.received();
    drop(end);
    assert!(closed(client));
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn owner_close_after_admission_cuts_a_silent_client_and_frees_the_slot() {
    let limits = Limits { total: 1, unauthenticated: 1, handshake: STEP };
    let mut s = stand(limits);
    let (client, id, end) = s.carried();
    s.admit(id);
    drop(end);
    assert!(closed(client), "a silent client is cut when the owner closes");
    // The only total permit is back once both copy threads ended.
    let (_again, _, _end) = s.carried();
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn owner_half_close_of_the_door_ends_the_relay() {
    for how in [Shutdown::Write, Shutdown::Both] {
        let s = stand(Limits::default());
        let (client, _, _end) = s.carried();
        assert!(s.close_door(how).is_ok());
        assert!(closed(client));
    }
}

#[test]
fn owner_that_stops_reading_fails_the_relay_within_the_limit() {
    let limit = Duration::from_millis(300);
    let limits = Limits { total: 64, unauthenticated: 4, handshake: STEP };
    let s = stand_with(Options { limits, door_limit: limit, reads: false, ..Options::default() });
    let mut clients = Vec::new();
    let started = Instant::now();
    // New connections keep coming; owner ends are bounded by the pending
    // limit, so the rest are refused at once, and after the limit the relay
    // leaves with the reason. Only the first `unauthenticated` can be taken
    // (accept is first come first served): those are kept to see them cut;
    // the refused ones are closed here at once, so this test holds a bounded
    // number of descriptors while its neighbours run in the same process.
    while !s.relay.is_finished() {
        assert!(started.elapsed() < STEP, "a stalled owner held the relay");
        if let Ok(c) = TcpStream::connect(s.addr) {
            if clients.len() < limits.unauthenticated {
                c.set_read_timeout(Some(STEP)).unwrap();
                clients.push(c);
            } else {
                // Refused anyway; do not churn ports while the writer waits.
                drop(c);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
    let err = s.relay.join().unwrap().unwrap_err().to_string();
    assert!(err.contains("did not take a connection"), "{err}");
    assert!(clients.into_iter().all(closed), "every client is cut when the relay leaves");
}

#[test]
fn owner_that_stops_receiving_fails_the_next_hand() {
    let mut s = stand(Limits::default());
    s.owner.as_ref().unwrap().shutdown(Shutdown::Read).unwrap();
    let client = s.connect();
    assert!(closed(client));
    let owner = s.owner.take();
    let err = s.relay.join().unwrap().unwrap_err().to_string();
    assert!(err.starts_with("owner door:"), "{err}");
    drop(owner);
}

static STARTS: AtomicUsize = AtomicUsize::new(0);

/// Fails the 2nd and 3rd copy-thread start (the first connection's second
/// thread and the next connection's first), then starts threads again.
fn flaky_spawn(name: &'static str, f: Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>> {
    match STARTS.fetch_add(1, Ordering::SeqCst) {
        1 | 2 => Err(io::Error::other("injected thread start failure")),
        _ => spawn_thread(name, f),
    }
}

#[test]
fn failed_thread_start_cuts_the_connection_and_frees_the_slot() {
    let limits = Limits { total: 1, unauthenticated: 1, handshake: STEP };
    let s = stand_with(Options { limits, spawn: flaky_spawn, ..Options::default() });
    let started = Instant::now();
    assert!(closed(s.connect()), "half-started connection is cut");
    // Refused for the total (the first's thread still ending) or cut for the
    // failed start: closed either way, and quickly.
    while STARTS.load(Ordering::SeqCst) < 3 {
        assert!(closed(s.connect()), "a connection with no thread is cut");
    }
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let (mut third, _, mut end) = s.carried();
    third.write_all(b"ok").unwrap();
    let mut got = [0; 2];
    end.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ok", "threads start again and the permit was freed");
    s.close_door(Shutdown::Both).unwrap();
}

#[test]
fn owner_close_frees_the_slot_while_the_client_does_not_read() {
    let limits = Limits { total: 1, unauthenticated: 1, handshake: STEP };
    let mut s = stand(limits);
    let (_client_not_reading, id, end) = s.carried();
    s.admit(id);
    // Fill the client's receive buffer and the relay's: the relay's write blocks.
    assert!(super::pump::tests::fill_until_stalled(&end) > 1 << 20);
    drop(end);
    // The only permit comes back although the client never read a byte.
    let (_next, _, _end) = s.carried();
    s.close_door(Shutdown::Both).unwrap();
}
