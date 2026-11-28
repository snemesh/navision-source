// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Watch stream of one admitted connection: the Hub Attach replay, then live updates, each a signed frame chained
//! to the one before, until the client cancels (any byte or its end), the socket is cut, or a terminal frame. The
//! connection is a `Wire` (the production owner's TLS channel, or the test owner's); frames are signed by the owner's
//! `Respond` port. No timer: a thread waits in `poll` on the socket and wakes the stream once.
//!
//! Cutoff semantics: a revoke shuts the socket and closes the gate; no stream byte is released after that. No signed
//! `Revoked` frame is promised: the client sees the transport end and must re-prove. Bytes the kernel accepted
//! before the cut are never retracted.
use super::activity::Projection;
use crate::{phone::owner::ports::Respond, server::Client};
use nova_agent::wire::Message;
use nova_phone::app::{encode, Context, Document, Id, Payload, Signed, Stream, StreamEvent};
use ring::rand::{SecureRandom, SystemRandom};
use std::{io, os::{fd::AsRawFd, unix::net::UnixStream}, sync::{mpsc::{Receiver, SyncSender}, Arc}, thread};

fn error(reason: impl std::fmt::Display) -> io::Error { io::Error::other(reason.to_string()) }
fn fresh() -> Id { let mut id = [0; 32]; SystemRandom::new().fill(&mut id).expect("system randomness"); id }

/// The connection a stream is written to.
pub(crate) trait Wire {
    fn send(&mut self, frame: &Signed) -> io::Result<()>;
    fn close(&mut self) -> io::Result<()>;
    /// Nothing from the peer is buffered yet (not even its close): the stream may go idle.
    fn quiet(&mut self) -> bool;
}

/// Hub lines are JSON; a leading NUL can never come from the journal broadcast.
pub(crate) const CANCEL: &str = "\0d1-watch-cancel";

/// Wait (no timer, no polling loop) until the client sends anything or the socket ends; then wake the stream.
fn cancel_watch(raw: &Arc<UnixStream>, wake: SyncSender<String>) -> io::Result<thread::JoinHandle<()>> {
    let socket = raw.try_clone()?;
    thread::Builder::new().name("nova-phone-watch-cancel".into()).spawn(move || {
        let mut fd = libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLIN | libc::POLLRDHUP, revents: 0 };
        // SAFETY: one initialized pollfd on a live descriptor this thread owns; shutdown by any owner path wakes it.
        while unsafe { libc::poll(&mut fd, 1, -1) } < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {}
        let _ = wake.send(CANCEL.into());
    })
}

struct Frames<'a> { respond: &'a dyn Respond, context: Context, proof: Id, subscription: Id, sequence: u64, previous: Id, cutoff: u64, budget: usize }
impl Frames<'_> {
    /// Sign the next frame; a data frame that exceeds the consumer's budget becomes the terminal Gap instead.
    fn next(&mut self, event: StreamEvent) -> io::Result<(Signed, bool)> {
        let mut terminal = matches!(event, StreamEvent::Gap | StreamEvent::Revoked);
        let mut signed = self.sign(event)?;
        if encode(&signed).map_err(error)?.len() > self.budget && !terminal {
            terminal = true; signed = self.sign(StreamEvent::Gap)?;
        }
        if encode(&signed).map_err(error)?.len() > self.budget { return Err(error("stream budget below terminal frame")); }
        self.previous = signed.digest().map_err(error)?; self.sequence += 1; Ok((signed, terminal))
    }
    fn sign(&self, event: StreamEvent) -> io::Result<Signed> {
        let previous = if self.sequence == 0 { [0; 32] } else { self.previous };
        self.respond.sign(Document { context: self.context.clone(), payload: Payload::Stream(Stream { proof: self.proof,
            subscription: self.subscription, sequence: self.sequence, previous, cutoff: self.cutoff, event }) }).map_err(error)
    }
}

fn entries(line: &str, client: &Client, projection: &Projection, out: &mut Vec<nova_phone::Entry>) {
    client.consumed(line);
    for line in line.lines() {
        if let Ok(Message::Entry { entry, .. }) = serde_json::from_str(line) { out.push(projection.entry(entry)); }
    }
}

/// One authorized Watch after its Hub Attach answered `last_seq`: the replay queued on `events`, then live updates,
/// until cancellation, cutoff or a terminal frame. Returns the last released frame.
pub(crate) struct Streamed<'a, W: Wire> {
    pub channel: &'a mut W, pub respond: &'a dyn Respond, pub client: Client, pub events: Receiver<String>, pub wake: SyncSender<String>,
    pub raw: Arc<UnixStream>, pub proof: &'a Signed, pub after: u64, pub budget: u32, pub last_seq: u64,
    /// `Watch`: text only; `WatchActivity`: with activity (docs/phone/b2-activity.md).
    pub projection: Projection,
}

pub(crate) fn stream<W: Wire>(w: Streamed<W>) -> io::Result<Option<Signed>> {
    let after = &w.after;
    let mut replay = vec![]; // Replay is seq >= after (Attach after-1); updates of N itself stay in the window.
    // Replay was queued synchronously by the actor before its Attached reply; the cancel watcher is not yet running.
    for line in w.events.try_iter() { entries(&line, &w.client, &w.projection, &mut replay); }
    let last_seq = w.last_seq;
    let mut frames = Frames { respond: w.respond, context: w.proof.document.context.clone(), proof: w.proof.digest().map_err(error)?, subscription: fresh(),
        sequence: 0, previous: [0; 32], cutoff: w.proof.document.context.grant, budget: w.budget as usize };
    let first = if *after == 0 { Some(StreamEvent::Ack { last_seq, boundary: None }) } else {
        // The NEWEST snapshot of mutable N in this batch is the proven boundary; older versions of N are superseded.
        let boundary = replay.iter().rposition(|e| e.seq == *after).map(|n| replay.remove(n));
        replay.retain(|e| e.seq != *after);
        boundary.map(|b| StreamEvent::Ack { last_seq, boundary: Some(b) })
    };
    let channel = w.channel;
    let (frame, mut terminal) = frames.next(first.unwrap_or(StreamEvent::Gap))?;
    channel.send(&frame)?; let mut last = Some(frame);
    if terminal { let _ = channel.close(); return Ok(last); }
    // Anything already buffered from the client (even close_notify) cancels the stream before it goes idle.
    if !channel.quiet() { return Ok(last); }
    let watcher = cancel_watch(&w.raw, w.wake)?;
    let result = (|| -> io::Result<()> {
        let mut pending = replay;
        loop {
            for entry in pending.drain(..) {
                let (frame, end) = frames.next(StreamEvent::Entry(entry))?;
                channel.send(&frame)?; last = Some(frame); terminal = end;
                if terminal { let _ = channel.close(); return Ok(()); }
            }
            let Ok(line) = w.events.recv() else { return Ok(()) };
            if line == CANCEL { return Ok(()); }
            entries(&line, &w.client, &w.projection, &mut pending);
            // Live updates of entries below the requested window are outside this subscription (verifier: seq >= after).
            pending.retain(|e| e.seq >= *after);
        }
    })();
    // Every exit wakes the cancel watcher: shut the socket, drop the queue so its send cannot block, then join.
    let _ = w.raw.shutdown(std::net::Shutdown::Both); drop(w.events);
    let _ = watcher.join();
    result.map(|_| last)
}
