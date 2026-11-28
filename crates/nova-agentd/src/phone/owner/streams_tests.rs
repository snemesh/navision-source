// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The cutoff on real kernel sockets: a writer blocked on a full socket (EAGAIN) is refused after a revoke, the peer
//! gets no byte the gate refused, and no stream escapes the shutdown. Each case is a real `socketpair`; the
//! `Streams` port here is the production `Sockets`, not a stub.
use super::*;
use crate::phone::owner::{cutoff::{Acknowledge, Cutoff, Forget}, feed::{tests::{binding, snapshot}, Change, Event, View}, ports::Registry};
use std::{io::Read, sync::mpsc};

struct Nothing;
impl Forget for Nothing { fn forget(&mut self, _: &Cut) {} }
#[derive(Default)]
struct Acks(Vec<u64>);
impl Acknowledge for Acks { fn done(&mut self, generation: u64) { self.0.push(generation); } }

fn setup() -> (Arc<Mutex<View>>, Gate, Cutoff) {
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(snapshot(1, &[1, 2], &[]));
    (view.clone(), Gate::new(view.clone()), Cutoff::new(view))
}

fn release(view: &Arc<Mutex<View>>, n: u8) -> Release { Release::new(binding(n), view.entry(&binding(n)).unwrap().revision) }

fn revoke(n: u8) -> Event { Event::Update { generation: 2, change: Change::Tombstone(binding(n)) } }

/// Starts `writer` on its own thread with `len` bytes; returns when it met EAGAIN (the socket buffer is full).
fn blocked(mut writer: Writer, len: usize) -> std::thread::JoinHandle<Result<(), WriteError>> {
    let (signal, wait) = mpsc::channel();
    writer.blocked = Some(signal);
    let thread = std::thread::spawn(move || writer.write(&vec![7u8; len]));
    wait.recv().expect("the writer met a full socket");
    thread
}

fn drain(mut peer: UnixStream) -> usize {
    let mut all = vec![];
    peer.read_to_end(&mut all).unwrap();
    all.len()
}

#[test]
fn a_revoke_ends_a_writer_blocked_on_a_full_socket_and_is_acknowledged_after() {
    let (view, gate, mut cutoff) = setup();
    let (owner_end, peer) = UnixStream::pair().unwrap();
    let mut sockets = Sockets::default();
    let writer = sockets.register(&gate, &release(&view, 1), 1, Arc::new(owner_end)).unwrap();
    const LEN: usize = 16 * 1024 * 1024;
    let thread = blocked(writer, LEN);
    let mut acks = Acks::default();
    cutoff.apply(revoke(1), &mut Nothing, &mut sockets, &mut acks).unwrap();
    assert_eq!(acks.0, vec![2], "acknowledged once the stream was shut");
    assert!(matches!(thread.join().unwrap(), Err(WriteError::Refused)), "woken by the shutdown, refused by the gate");
    assert_eq!(sockets.count(), 0);
    let got = drain(peer);
    assert!(got < LEN, "the peer got {got} of {LEN}: only what the kernel took before the cut, then EOF");
}

#[test]
fn the_gate_alone_refuses_the_retry_after_eagain_even_before_any_shutdown() {
    // The revoke is applied to the view only (the `Streams` port has not run yet): the peer reads, room appears, the
    // writer asks the gate again with the same token and is refused. Nothing beyond the bytes queued before the
    // revoke reaches the peer.
    let (view, gate, _) = setup();
    let (owner_end, peer) = UnixStream::pair().unwrap();
    let writer = Sockets::default().register(&gate, &release(&view, 1), 1, Arc::new(owner_end)).unwrap();
    const LEN: usize = 16 * 1024 * 1024;
    let thread = blocked(writer, LEN);
    view.lock().unwrap().apply(revoke(1));
    let mut queued: libc::c_int = 0;
    // SAFETY: a valid descriptor; FIONREAD writes one int: the bytes waiting for the peer at the revoke.
    assert_eq!(unsafe { libc::ioctl(peer.as_raw_fd(), libc::FIONREAD, &mut queued) }, 0);
    peer.set_nonblocking(false).unwrap();
    let reader = std::thread::spawn(move || drain(peer));
    assert!(matches!(thread.join().unwrap(), Err(WriteError::Refused)));
    // The writer is done and the owner's end dropped with it: the peer reads to EOF.
    let got = reader.join().unwrap();
    assert!(got < LEN);
    assert_eq!(got, queued as usize, "no byte was sent after the revoke");
}

#[test]
fn a_stream_registered_with_a_token_from_before_the_cut_is_refused() {
    let (view, gate, _) = setup();
    let token = release(&view, 1);
    view.lock().unwrap().apply(revoke(1));
    let (owner_end, _peer) = UnixStream::pair().unwrap();
    let sockets = Sockets::default();
    assert!(matches!(sockets.register(&gate, &token, 1, Arc::new(owner_end)), Err(WriteError::Refused)));
    assert_eq!(sockets.count(), 0, "no stream escapes the shutdown by registering late");
}

#[test]
fn a_cut_of_another_binding_leaves_the_stream_and_a_partial_write_continues_from_its_offset() {
    let (view, gate, mut cutoff) = setup();
    let (owner_end, peer) = UnixStream::pair().unwrap();
    let mut sockets = Sockets::default();
    let mut writer = sockets.register(&gate, &release(&view, 1), 1, Arc::new(owner_end)).unwrap();
    cutoff.apply(revoke(2), &mut Nothing, &mut sockets, &mut Acks::default()).unwrap();
    assert_eq!(sockets.count(), 1);
    let payload: Vec<u8> = (0..4 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    let expected = payload.clone();
    let reader = std::thread::spawn(move || { let mut peer = peer; let mut all = vec![]; peer.read_to_end(&mut all).unwrap(); all });
    writer.write(&payload).unwrap();
    sockets.gone(&writer);
    drop(writer);
    assert_eq!(reader.join().unwrap(), expected, "every byte once, in order, across EAGAIN and partial sends");
    assert_eq!(sockets.count(), 0);
}

#[test]
fn a_repeated_connection_id_is_refused_and_cannot_hide_a_socket_from_the_cut() {
    // Review 584: a replaced socket of the same id would escape the shutdown while its writer waits in poll.
    let (view, gate, mut cutoff) = setup();
    let (first_end, first_peer) = UnixStream::pair().unwrap();
    let mut sockets = Sockets::default();
    let writer = sockets.register(&gate, &release(&view, 1), 1, Arc::new(first_end)).unwrap();
    let (second_end, _second_peer) = UnixStream::pair().unwrap();
    assert!(matches!(sockets.register(&gate, &release(&view, 1), 1, Arc::new(second_end)), Err(WriteError::Io(_))));
    assert_eq!(sockets.count(), 1);
    let thread = blocked(writer, 16 * 1024 * 1024);
    cutoff.apply(revoke(1), &mut Nothing, &mut sockets, &mut Acks::default()).unwrap();
    assert!(matches!(thread.join().unwrap(), Err(WriteError::Refused)), "the first writer's own socket was shut down");
    assert!(drain(first_peer) < 16 * 1024 * 1024);
}

#[test]
fn gone_removes_only_its_own_socket() {
    let (view, gate, _) = setup();
    let sockets = Sockets::default();
    let (a, _pa) = UnixStream::pair().unwrap();
    let first = sockets.register(&gate, &release(&view, 1), 1, Arc::new(a)).unwrap();
    sockets.gone(&first);
    let (b, _pb) = UnixStream::pair().unwrap();
    let _second = sockets.register(&gate, &release(&view, 1), 1, Arc::new(b)).unwrap();
    sockets.gone(&first);
    assert_eq!(sockets.count(), 1, "a late `gone` of the old connection leaves the new one under the same id");
}
