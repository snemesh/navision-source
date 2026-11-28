// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed Watch over actual local TLS into the actual Hub subscription: continuity, cutoff and blocked writers.
use super::*;
use super::gateway::{Fault, send, receive};
use super::tests::{Runtime, begin, proof};
use crate::{actor::Msg, server::Client};
use nova_agent::wire::{Message, Request};
use std::{io, os::{fd::AsRawFd, unix::net::UnixStream}, sync::mpsc, thread::{self, JoinHandle}, time::Duration};
use tls::{adapter::{self, Channel}, sockets};

/// Bounds a test that would otherwise hang on a regression (no product timeout; synthetic local sockets only).
const WATCHDOG: Duration = Duration::from_secs(10);
const BUDGET: u32 = 512 * 1024;

struct Open { channel: Channel, verifier: StreamVerifier, owner: JoinHandle<io::Result<Option<Signed>>>, relay: Option<sockets::Relay> }
impl Open {
    /// Next frame, verified as the client would: signature, context, proof, subscription chain, cutoff and terminal state.
    fn frame(&mut self) -> io::Result<Stream> {
        let signed = receive(&mut self.channel)?;
        self.verifier.receive(&signed, &keys::public(true)).map_err(error)?;
        let Payload::Stream(frame) = signed.document.payload else { return Err(error("not stream")) };
        Ok(frame)
    }
    /// Frames until one carries `text`; every frame before it is also verified.
    fn until(&mut self, text: &str) -> io::Result<Vec<Stream>> {
        let mut seen = vec![];
        loop {
            let frame = self.frame()?; let hit = shows(&frame, text); seen.push(frame);
            if hit { return Ok(seen); }
        }
    }
    fn finish(self) -> io::Result<Option<Signed>> {
        let Open { mut channel, owner, relay, .. } = self; let _ = channel.close(); drop(channel);
        let result = owner.join().unwrap(); if let Some(relay) = relay { relay.finish(); } result
    }
}
fn shows(frame: &Stream, text: &str) -> bool {
    let entry = match &frame.event { StreamEvent::Entry(e) => Some(e), StreamEvent::Ack { boundary, .. } => boundary.as_ref(), _ => None };
    entry.is_some_and(|e| matches!(&e.content, nova_phone::Content::User { text: t } if t == text))
}
fn watch(r: &Runtime, session: usize, project: &str, after: u64, budget: u32) -> Intent {
    Intent::Watch { target: r.gateway.target(r.sessions[session], project), after, budget }
}
/// Open a Watch on a fresh connection. `direct` skips the relay so the owner's kernel buffer is the client's.
fn open(r: &Runtime, intent: Intent, direct: Option<(UnixStream, UnixStream)>, before_proof: impl FnOnce(&UnixStream)) -> io::Result<Open> {
    let (config, server) = adapter::configs();
    let (a, b, relay) = match direct { Some((a, b)) => (a, b, None), None => { let (a, b, r) = sockets::relayed(); (a, b, Some(r)) } };
    let owner_socket = b.try_clone()?; let gateway = r.gateway.clone();
    let owner = thread::spawn(move || gateway.serve_any(b, server, Fault::None));
    let mut channel = Channel::client(a, config).map_err(error)?;
    let challenge = begin(&mut channel, intent.clone(), r.gateway.grant());
    before_proof(&owner_socket);
    let p = proof(&challenge); send(&mut channel, &p)?;
    let verifier = StreamVerifier::new(challenge.document.context.clone(), p.digest().map_err(error)?, &intent).map_err(error)?;
    Ok(Open { channel, verifier, owner, relay })
}
pub(super) fn record(r: &Runtime, session: usize, text: &str) {
    let (id, text) = (r.sessions[session], text.to_string());
    r.gateway.on_hub(move |hub| if hub.phone_test_record(id, &text) { Ok(()) } else { Err("no session".into()) }).unwrap();
}
pub(super) fn subscribers(r: &Runtime, session: usize) -> usize {
    let (id, (tx, rx)) = (r.sessions[session], mpsc::channel());
    r.gateway.on_hub(move |hub| { let _ = tx.send(hub.phone_subscribers(id)); Ok(()) }).unwrap(); rx.recv().unwrap()
}
pub(super) fn join_project(r: &Runtime, session: usize, project: &str) {
    let (tx, _events) = mpsc::sync_channel(16); let local = Client::new(9_000_000, tx, None); let (reply, rx) = mpsc::channel();
    r.gateway.hub.send(Msg::Request { client: local, req: Request::JoinProject { id: r.sessions[session], project: project.into() }, reply }).unwrap();
    assert!(matches!(rx.recv().unwrap(), Message::Ok));
}
/// Join, but fail the test instead of hanging if the owner never ends.
fn ends<T: Send + 'static>(handle: JoinHandle<T>) -> T {
    let (tx, rx) = mpsc::channel(); thread::spawn(move || { let _ = tx.send(handle.join()); });
    rx.recv_timeout(WATCHDOG).expect("owner stream did not end").unwrap()
}
fn ack(frame: &Stream) -> (u64, Option<u64>) {
    let StreamEvent::Ack { last_seq, boundary } = &frame.event else { panic!("first frame must be Ack, got {frame:?}") };
    (*last_seq, boundary.as_ref().map(|e| e.seq))
}

#[test]
fn signed_watch_replays_proven_boundary_streams_live_and_cancel_unsubscribes() {
    let r = Runtime::new(); record(&r, 0, "w1"); record(&r, 0, "w2");
    let mut o = open(&r, watch(&r, 0, &r.project, 0, BUDGET), None, |_| {}).unwrap();
    let first = o.frame().unwrap(); assert_eq!(ack(&first).1, None);
    let replay = o.until("w2").unwrap(); assert!(replay.iter().any(|f| shows(f, "w1")));
    let StreamEvent::Entry(w2) = &replay.last().unwrap().event else { unreachable!() }; let n = w2.seq;
    assert_eq!(subscribers(&r, 0), 1);
    record(&r, 0, "w3"); o.until("w3").unwrap();
    assert!(o.finish().unwrap().is_some()); assert_eq!(subscribers(&r, 0), 0, "client close removes the actual Hub subscription");

    // after=N proves the mutable boundary N inclusively, then continues strictly after it.
    let mut o = open(&r, watch(&r, 0, &r.project, n, BUDGET), None, |_| {}).unwrap();
    let first = o.frame().unwrap(); assert_eq!(ack(&first).1, Some(n)); assert!(shows(&first, "w2"));
    let next = o.frame().unwrap(); assert!(shows(&next, "w3"), "first Entry after the boundary: {next:?}"); o.finish().unwrap();

    // A boundary the owner cannot prove is an initial signed Gap; the stream is terminal and nothing follows.
    let mut o = open(&r, watch(&r, 0, &r.project, n + 1000, BUDGET), None, |_| {}).unwrap();
    assert_eq!(o.frame().unwrap().event, StreamEvent::Gap); assert!(o.frame().is_err());
    assert!(o.finish().unwrap().is_some()); assert_eq!(subscribers(&r, 0), 0);
}

#[test]
fn frame_over_consumer_budget_becomes_terminal_gap_never_a_truncated_entry() {
    let r = Runtime::new(); record(&r, 0, &"x".repeat(8 * 1024));
    let mut o = open(&r, watch(&r, 0, &r.project, 0, 2048), None, |_| {}).unwrap();
    ack(&o.frame().unwrap());
    let mut frame = o.frame().unwrap();
    while matches!(frame.event, StreamEvent::Entry(_)) { frame = o.frame().unwrap(); }
    assert_eq!(frame.event, StreamEvent::Gap); assert!(o.frame().is_err()); o.finish().unwrap();
}

#[test]
fn client_input_after_proof_cancels_the_watch_and_its_subscription() {
    let r = Runtime::new(); let mut o = open(&r, watch(&r, 0, &r.project, 0, BUDGET), None, |_| {}).unwrap();
    ack(&o.frame().unwrap()); o.channel.send(b"second intent").unwrap();
    let Open { owner, relay, channel, .. } = o; assert!(ends(owner).unwrap().is_some());
    drop(channel); relay.unwrap().finish(); assert_eq!(subscribers(&r, 0), 0);
}

#[test]
fn idle_watch_cutoff_by_revoke_grant_revision_or_project_move_releases_nothing_after_ack() {
    for which in ["revoke", "grant", "move"] {
        let r = Runtime::new();
        let mut cut = open(&r, watch(&r, 0, &r.project, 0, BUDGET), None, |_| {}).unwrap();
        ack(&cut.frame().unwrap()); record(&r, 0, "live-A"); cut.until("live-A").unwrap();
        let mut other = open(&r, watch(&r, 1, "signed-project-B", 0, BUDGET), None, |_| {}).unwrap();
        ack(&other.frame().unwrap()); record(&r, 1, "live-B"); other.until("live-B").unwrap();
        // The decision returns (ACK) from the Hub actor turn; it never waits for a writer.
        match which { "revoke" => r.gateway.revoke().unwrap(), "grant" => r.gateway.advance_grant().unwrap(),
            _ => join_project(&r, 0, "signed-project-B") }
        record(&r, 0, "after-ack-A"); record(&r, 1, "after-ack-B");
        while let Ok(f) = cut.frame() { assert!(!shows(&f, "after-ack-A"), "{which}: released after ACK"); }
        let Open { owner, relay, channel, .. } = cut; drop(channel); let _ = ends(owner); relay.unwrap().finish();
        assert_eq!(subscribers(&r, 0), 0, "{which}: subscription removed");
        if which == "move" {
            other.until("after-ack-B").unwrap(); assert_eq!(subscribers(&r, 1), 1, "unaffected registration keeps streaming");
            let stale = open(&r, watch(&r, 0, &r.project, 0, BUDGET), None, |_| {}).unwrap();
            let Open { mut channel, owner, relay, .. } = stale;
            assert!(receive(&mut channel).is_err(), "old project scope gets no stream"); drop(channel);
            assert!(ends(owner).is_err()); relay.unwrap().finish();
            let mut fresh = open(&r, watch(&r, 0, "signed-project-B", 0, BUDGET), None, |_| {}).unwrap();
            ack(&fresh.frame().unwrap()); fresh.until("after-ack-A").unwrap(); fresh.finish().unwrap();
        } else {
            let _ = other.frame().map(|f| assert!(!shows(&f, "after-ack-B")));
        }
        let _ = other.finish();
        if which == "grant" {
            // The new revision may stream again, including what was journaled while the old one was cut off.
            let mut fresh = open(&r, watch(&r, 0, &r.project, 0, BUDGET), None, |_| {}).unwrap();
            ack(&fresh.frame().unwrap()); fresh.until("after-ack-A").unwrap(); fresh.finish().unwrap();
        }
        if which == "revoke" {
            let (config, server) = adapter::configs(); let (a, b, relay) = sockets::relayed(); let gateway = r.gateway.clone();
            let owner = thread::spawn(move || gateway.serve_any(b, server, Fault::None));
            let mut channel = Channel::client(a, config).unwrap(); channel.handshake().unwrap();
            let mut c = keys::initial(channel.exporter.unwrap()); c.grant = r.gateway.grant(); c.attempt = fresh(); c.client_nonce = fresh();
            // Refused at connection registration already; the intent write may meet a closed pipe.
            let _ = send(&mut channel, &keys::sign(Document { context: c, payload: Payload::Intent(watch(&r, 0, &r.project, 0, BUDGET)) }));
            assert!(receive(&mut channel).is_err(), "revoked device gets no challenge"); drop(channel);
            assert!(ends(owner).is_err()); relay.finish();
        }
    }
}

fn small_buffer(socket: &UnixStream, option: libc::c_int) {
    let size: libc::c_int = 4096;
    // SAFETY: valid descriptor and a correctly sized int option value for this one call.
    let r = unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, option, (&size as *const libc::c_int).cast(), 4) };
    assert_eq!(r, 0);
}

#[test]
fn blocked_writer_revoke_ack_does_not_wait_and_no_entry_after_ack_reaches_the_client() {
    // open=true: revoke does NOT shut the socket, so only the permit write gate stands between queued replay and the client.
    for open_socket in [false, true] {
        let r = Runtime::new(); if open_socket { r.gateway.authority.keep_sockets_open(); }
        for n in 0..48 { record(&r, 0, &format!("bulk-{n}-{}", "y".repeat(6 * 1024))); }
        let (client, owner) = sockets::pair(); small_buffer(&client, libc::SO_RCVBUF);
        let (blocked, waiting) = mpsc::channel();
        let gateway = r.gateway.clone();
        let mut o = open(&r, watch(&r, 0, &r.project, 0, BUDGET), Some((client, owner)), move |owner| {
            small_buffer(owner, libc::SO_SNDBUF); gateway.authority.on_blocked(blocked);
        }).unwrap();
        waiting.recv_timeout(WATCHDOG).expect("owner writer must block on the full kernel buffer");
        let gateway = r.gateway.clone(); let (done, acked) = mpsc::channel();
        thread::spawn(move || { let _ = done.send(gateway.revoke()); });
        acked.recv_timeout(WATCHDOG).expect("revoke ACK must not wait for the blocked writer").unwrap();
        record(&r, 0, "after-ack");
        // Reading frees the kernel buffer: with the socket open the woken writer must hit the gate, not the peer.
        let mut released = 0;
        while let Ok(f) = o.frame() { assert!(!shows(&f, "after-ack")); released += 1; }
        assert!(released >= 1, "at least the Ack was released before the decision");
        assert!(released < 49, "open={open_socket}: queued replay was cut, not completed: {released}");
        let Open { owner, channel, .. } = o; drop(channel);
        let refused = ends(owner).unwrap_err().to_string();
        if open_socket { assert!(refused.contains("revoked release"), "the gate itself refused: {refused}"); }
        assert_eq!(subscribers(&r, 0), 0);
    }
}
