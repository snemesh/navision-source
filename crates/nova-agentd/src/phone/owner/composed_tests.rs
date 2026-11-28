// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The composed path on real processes and sockets (P5): a TCP client → the real `nova-phoned --relay` binary → the
//! door → `Door`, `Sockets`, `Writer` under the `Gate` → `Cutoff` with the production `Sockets` port. No stub stands
//! in for the cutoff. TLS is not in this path (the bytes are opaque to relay and cutoff alike; the owner's TLS comes
//! with the owner adapter's listener). Explicit: `NOVA_PHONED=<binary>` and `--ignored` (`scripts/check-phone-cutoff`).
use super::{cutoff::{Acknowledge, Cutoff, Forget}, door::Door, feed::{tests::{binding, snapshot}, Change, Cut, Event, View},
    gate::{Gate, Release}, ports::Registry, streams::{Sockets, WriteError}};
use std::{io::{BufRead, BufReader, Read}, net::TcpStream, os::{fd::AsRawFd, unix::{net::UnixStream, process::CommandExt}},
    process::{Child, Command, Stdio}, sync::{mpsc, Arc, Mutex}, time::Duration};

/// A guard against a hang, not a deadline of the behaviour: every step below answers in milliseconds.
const HANG: Duration = Duration::from_secs(60);

struct Nothing;
impl Forget for Nothing { fn forget(&mut self, _: &Cut) {} }
#[derive(Default)]
struct Acks(Vec<u64>);
impl Acknowledge for Acks { fn done(&mut self, generation: u64) { self.0.push(generation); } }

pub(crate) struct Relay { child: Child, pub port: u16 }
impl Drop for Relay { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

/// Starts the real relay with `door` as its owner descriptor (fd 3 in the child, the only one it inherits).
pub(crate) fn relay(door: UnixStream, extra: &[&str]) -> Option<Relay> {
    let Ok(binary) = std::env::var("NOVA_PHONED") else { eprintln!("skipped: NOVA_PHONED is not set"); return None };
    let fd = door.as_raw_fd();
    let mut command = Command::new(binary);
    command.args(["--relay", "--listen", "127.0.0.1:0", "--owner-fd", "3"]).args(extra).stdout(Stdio::piped());
    // SAFETY: only async-signal-safe dup2 between fork and exec; dup2 clears CLOEXEC on the copy.
    unsafe { command.pre_exec(move || if libc::dup2(fd, 3) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }); }
    let mut child = command.spawn().unwrap();
    drop(door);
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.trim().strip_prefix("relay 127.0.0.1:").unwrap_or_else(|| panic!("relay said {line:?}")).parse().unwrap();
    Some(Relay { child, port })
}

/// The relay's connection copier threads (named `relay-in`/`relay-out`) and its open descriptors, from /proc.
fn held(relay: &Relay) -> (usize, usize) {
    let dir = |what: &str| std::fs::read_dir(format!("/proc/{}/{what}", relay.child.id())).unwrap();
    let copiers = dir("task").filter(|t| {
        let comm = std::fs::read_to_string(t.as_ref().unwrap().path().join("comm")).unwrap_or_default();
        matches!(comm.trim(), "relay-in" | "relay-out")
    }).count();
    (copiers, dir("fd").count())
}

/// Waits until the relay holds no more than `baseline`: no event tells a thread's end from outside the process, so
/// /proc is sampled, each sample a short park, the whole bounded by `HANG` as a guard against a hang.
fn back_to(relay: &Relay, baseline: (usize, usize)) -> (usize, usize) {
    let start = std::time::Instant::now();
    loop {
        let now = held(relay);
        if (now.0 <= baseline.0 && now.1 <= baseline.1) || start.elapsed() > HANG { return now; }
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

/// Reads `stream` to its end on a thread; the count arrives on the channel.
fn read_all(mut stream: TcpStream) -> mpsc::Receiver<std::io::Result<usize>> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || { let mut all = vec![]; let _ = done.send(stream.read_to_end(&mut all).map(|_| all.len())); });
    result
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-cutoff"]
fn a_revoke_through_the_real_relay_ends_the_blocked_stream_and_leaves_the_other() {
    let (owner, relay_end) = UnixStream::pair().unwrap();
    let Some(relay) = relay(relay_end, &[]) else { return };
    let mut door = Door::new(owner);
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(snapshot(1, &[1, 2], &[]));
    let (gate, mut cutoff, mut sockets) = (Gate::new(view.clone()), Cutoff::new(view.clone()), Sockets::default());
    let release = |n: u8| Release::new(binding(n), view.entry(&binding(n)).unwrap().revision);

    // Two phones' connections; the first never reads, so its writer fills relay and TCP buffers and meets EAGAIN.
    let revoked_client = TcpStream::connect(("127.0.0.1", relay.port)).unwrap();
    let (first, stream) = door.next().unwrap().expect("the relay handed the first connection");
    door.admitted(first).unwrap();
    let mut writer = sockets.register(&gate, &release(1), first, Arc::new(stream)).unwrap();
    let mut other_client = TcpStream::connect(("127.0.0.1", relay.port)).unwrap();
    let (second, stream) = door.next().unwrap().expect("the second connection");
    door.admitted(second).unwrap();
    let stream = Arc::new(stream);
    let mut other = sockets.register(&gate, &release(2), second, stream.clone()).unwrap();

    const LEN: usize = 256 * 1024 * 1024;
    let (signal, blocked) = mpsc::channel();
    writer.blocked = Some(signal);
    let (done, written) = mpsc::channel();
    std::thread::spawn(move || { let _ = done.send(writer.write(&vec![7u8; LEN])); });
    blocked.recv_timeout(HANG).expect("the writer met a full path (EAGAIN)");

    let mut acks = Acks::default();
    cutoff.apply(Event::Update { generation: 2, change: Change::Tombstone(binding(1)) }, &mut Nothing, &mut sockets, &mut acks).unwrap();
    assert_eq!(acks.0, vec![2]);
    assert!(matches!(written.recv_timeout(HANG).expect("the writer ended"), Err(WriteError::Refused)), "refused after the revoke");
    let got = read_all(revoked_client).recv_timeout(HANG).expect("the client saw its connection end");
    eprintln!("revoked client: {got:?} of {LEN}");
    let got = got.expect("an orderly end of the connection");
    assert!(got < LEN, "{got}: a prefix, then the end — never the whole");

    // The other phone's stream is untouched, both ways, through the same relay.
    other.write(b"still here").unwrap();
    let mut answer = [0u8; 10];
    other_client.set_read_timeout(Some(HANG)).unwrap();
    stream.set_read_timeout(Some(HANG)).unwrap();
    other_client.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"still here");
    use std::io::Write;
    other_client.write_all(b"and back").unwrap();
    let mut back = [0u8; 8];
    (&*stream).read_exact(&mut back).unwrap();
    assert_eq!(&back, b"and back", "the client's bytes reach the owner through the relay");
    assert_eq!(sockets.count(), 1);
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-cutoff"]
fn a_revoke_frees_the_relays_slot_even_when_the_client_never_reads() {
    // Review 579's HIGH seen from the owner: one slot, the client never reads, the owner's writer is blocked on the
    // full path; the revoke (production `Sockets` shutdown) must give the slot back so the next phone gets in.
    let (owner, relay_end) = UnixStream::pair().unwrap();
    let Some(relay) = relay(relay_end, &["--max-connections", "1"]) else { return };
    let mut door = Door::new(owner);
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(snapshot(1, &[1, 2], &[]));
    let (gate, mut cutoff, mut sockets) = (Gate::new(view.clone()), Cutoff::new(view.clone()), Sockets::default());
    let release = |n: u8| Release::new(binding(n), view.entry(&binding(n)).unwrap().revision);

    // Idle: no copier thread; the descriptors (stdio, listener, door) do not depend on the relay's thread start.
    let baseline = held(&relay);
    assert_eq!(baseline.0, 0);
    let _silent = TcpStream::connect(("127.0.0.1", relay.port)).unwrap();
    let (id, stream) = door.next().unwrap().expect("the first connection");
    door.admitted(id).unwrap();
    let mut writer = sockets.register(&gate, &release(1), id, Arc::new(stream)).unwrap();
    let (signal, blocked) = mpsc::channel();
    writer.blocked = Some(signal);
    let (done, written) = mpsc::channel();
    std::thread::spawn(move || { let _ = done.send(writer.write(&vec![7u8; 256 * 1024 * 1024])); });
    blocked.recv_timeout(HANG).expect("the writer met a full path (EAGAIN)");

    cutoff.apply(Event::Update { generation: 2, change: Change::Tombstone(binding(1)) }, &mut Nothing, &mut sockets, &mut Acks::default())
        .unwrap();
    assert!(matches!(written.recv_timeout(HANG).expect("the writer ended"), Err(WriteError::Refused)));
    // Review 579's HIGH: the relay's copier blocked on the silent client's TCP must still see the owner's shutdown.
    let after = back_to(&relay, baseline);
    eprintln!("relay held {baseline:?} at idle, {after:?} after the revoke");
    assert!(after.0 <= baseline.0 && after.1 <= baseline.1, "the relay still holds {after:?} (copier threads, fds) over {baseline:?}");
    // The silent client still holds its TCP end and reads nothing; the next phone must still get the one slot.
    let (handed, next) = mpsc::channel();
    // The stream and the door are sent back, not dropped: dropping the owner's end refuses the connection, dropping
    // the door ends the relay.
    std::thread::spawn(move || { let next = door.next(); let _ = handed.send((next, door)); });
    let mut second = TcpStream::connect(("127.0.0.1", relay.port)).unwrap();
    let (handed, _door) = next.recv_timeout(HANG).expect("the relay handed the next connection");
    let (next_id, _kept) = handed.unwrap().expect("not the door's end");
    assert_ne!(next_id, id, "a new connection in the freed slot");
    second.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
    let mut probe = [0u8; 1];
    assert!(!matches!(second.read(&mut probe), Ok(0)), "the next client is not closed at once (not refused for lack of room)");
}
