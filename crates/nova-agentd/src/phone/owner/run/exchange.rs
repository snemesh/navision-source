// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One connection from the relay's door to its end: TLS 1.3 under the owner's transport key → the exporter → the
//! connection budget → `Admission` (challenge, proof) → `A id` to the relay → the intent's actor turn (`consume`) →
//! the answer signed by the response key and written ONLY through the `Writer` under the gate. Before admission no
//! byte of a binding's work is released: the challenge goes straight to the socket. Time before `A id` is bounded by
//! the relay's handshake limit (b2-relay.md), so a silent peer's read here ends with the relay's cut.
use super::{client_id, consume, Admit, End, Owner};
use crate::{actor::Msg, phone::{owner::{budget::{Budget, Conn, Overflow}, frame::MAX_ENCODED, gate::Release, ports::{Clock, Respond},
    streams::{WriteError, Writer},
    tls::Channel, pair::{self, Ended}}, serve::{activity::{Projection, Seen}, watch::{stream, Streamed}}}, server::Client};
use nova_phone::app::{Document, Intent};
use std::{io, os::unix::net::UnixStream, sync::{mpsc, Arc, Mutex}};

fn failed(e: impl std::fmt::Display) -> End { End::Failed(e.to_string()) }

pub(super) fn serve(owner: &Owner, admit: &Admit, id: u64, socket: UnixStream) -> End {
    // The connection's kind is its first frame's (b2-pairing-transport.md): read after the handshake, below.
    let conn = match owner.budget.lock() {
        Ok(mut budget) => match budget.accept(owner.clock.now()) { Ok(conn) => conn, Err(o) => return End::Over(o) },
        Err(_) => return failed("budget poisoned"),
    };
    let end = match run(owner, admit, id, conn, socket) { Ok(what) => End::Answered(what), Err(end) => end };
    if let Ok(mut budget) = owner.budget.lock() { budget.close(conn); }
    end
}

/// A step of the budget for this connection; an overflow ends it.
fn spend(owner: &Owner, step: impl FnOnce(&mut Budget, u64) -> Result<(), Overflow>) -> Result<(), End> {
    let mut budget = owner.budget.lock().map_err(failed)?;
    step(&mut budget, owner.clock.now()).map_err(End::Over)
}

fn run(owner: &Owner, admit: &Admit, id: u64, conn: Conn, socket: UnixStream) -> Result<&'static str, End> {
    let raw = Arc::new(socket.try_clone().map_err(failed)?);
    let mut channel = Channel::new(socket, &owner.transport).map_err(failed)?;
    let exporter = channel.handshake().map_err(failed)?;
    let first = channel.read_frame(MAX_ENCODED).map_err(failed)?;
    if pairing(&first) {
        // A pairing connection: it leaves the application budget at once (review 587, 1) and has its own.
        if let Ok(mut budget) = owner.budget.lock() { budget.close(conn); }
        let Some(authority) = &owner.authority else { return Err(End::Pairing(Ended::Refused("no authority".into()))) };
        let ended = pair::serve(&mut channel, &raw, &first, &owner.pairings, authority.as_ref(), || admit.admitted(id));
        return match ended { Ended::Confirmed(_) => Ok("pairing"), other => Err(End::Pairing(other)) };
    }
    let request = nova_phone::app::decode(&first).map_err(failed)?;
    spend(owner, |b, now| b.frame(conn, now))?;
    let challenge = owner.admission.lock().map_err(failed)?.challenge(&request, exporter).map_err(End::Refused)?;
    let binding = request.document.context.binding.clone();
    spend(owner, |b, now| b.claim(conn, &binding, now))?;
    channel.send(&challenge).map_err(failed)?;
    let proof = channel.receive(MAX_ENCODED).map_err(failed)?;
    spend(owner, |b, now| b.frame(conn, now))?;
    let admitted = owner.admission.lock().map_err(failed)?.prove(&proof, exporter).map_err(End::Refused)?;
    spend(owner, |b, now| b.authenticate(conn, now))?;
    admit.admitted(id).map_err(failed)?;
    // `Watch` streams text only; `WatchActivity` the same journal with activity (docs/phone/b2-activity.md).
    let watched = match &admitted.intent {
        Intent::Watch { target, after, budget } => Some((target, after, budget, false)),
        Intent::WatchActivity { target, after, budget } => Some((target, after, budget, true)),
        _ => None,
    };
    if let Some((target, after, budget, activity)) = watched {
        spend(owner, |b, _| b.watch(conn))?;
        let (tx, events) = mpsc::sync_channel(crate::server::QUEUE);
        let mut client = Client::new(client_id(), tx.clone(), Some(raw.clone()));
        client.snapshots = true;
        let gone = client.id;
        // Attach one below `after`: the boundary snapshot N is replayed inclusively and must be proven.
        let (release, last_seq, pending) = consume::attach_seen(owner, &admitted, &client, target, after.saturating_sub(1))?;
        let projection = if activity { Projection::Activity(Seen::new(pending, last_seq)) } else { Projection::Text };
        let writer = gated(owner, &mut channel, &release, id, &raw)?;
        let streamed = stream(Streamed { channel: &mut channel, respond: &owner.key, client, events, wake: tx, raw: raw.clone(), proof: &proof,
            after: *after, budget: *budget, last_seq, projection });
        finish(owner, &writer);
        let _ = owner.hub.send(Msg::Gone(gone));
        return if cut(owner, &release) { Err(End::Cut) } else { streamed.map(|_| "watch").map_err(failed) };
    }
    if let Intent::Talk { .. } = &admitted.intent { return super::talk::serve::serve(owner, &admitted, &mut channel, id, &raw); }
    let client = Client::new(client_id(), mpsc::sync_channel(1).0, None);
    let (release, payload, what) = consume::answer(owner, &admitted, &client)?;
    let answer = owner.key.sign(Document { context: admitted.context.clone(), payload }).map_err(failed)?;
    let writer = gated(owner, &mut channel, &release, id, &raw)?;
    let sent = channel.send(&answer).and_then(|_| channel.close()).and_then(|_| channel.expect_clean_end());
    finish(owner, &writer);
    if cut(owner, &release) { return Err(End::Cut); }
    sent.map(|_| what).map_err(failed)
}

/// The connection's kind from its first frame (b2-pairing-transport.md P1): a pairing connection opens with the bare
/// `Commit` — 64 bytes, `offer ‖ commitment`, no magic (only signed trust documents carry `trust::MAGIC`, in their
/// preimage); an application connection with a signed document that begins with `app::MAGIC`. Each is then decoded
/// strictly by its own grammar; a frame that is neither goes to `app::decode` and is refused there as before.
pub(super) fn pairing(first: &[u8]) -> bool {
    !first.starts_with(nova_phone::app::MAGIC) && nova_phone::trust::Commit::decode(first).is_ok()
}

/// Registers the connection's stream under `release` (refused if the binding was cut since) and routes every later
/// TLS write of `channel` through its `Writer`.
pub(super) fn gated(owner: &Owner, channel: &mut Channel, release: &Release, id: u64, raw: &Arc<UnixStream>) -> Result<Arc<Mutex<Writer>>, End> {
    let writer = owner.sockets.register(&owner.gate, release, id, raw.clone()).map_err(|e| match e {
        WriteError::Refused => End::Cut, WriteError::Io(e) => failed(e) })?;
    let writer = Arc::new(Mutex::new(writer));
    let w = writer.clone();
    channel.guard(Arc::new(move |bytes: &[u8]| {
        let mut writer = w.lock().map_err(|_| io::Error::other("writer poisoned"))?;
        match writer.write(bytes) {
            Ok(()) => Ok(bytes.len()),
            Err(WriteError::Refused) => Err(io::Error::other("refused: the binding was cut")),
            Err(WriteError::Io(e)) => Err(e),
        }
    }));
    Ok(writer)
}

/// Whether the connection's release no longer holds: whatever the stream saw last, its binding was cut.
pub(super) fn cut(owner: &Owner, release: &Release) -> bool { owner.gate.send(release, || ()).is_err() }

/// The connection ended by itself: its socket leaves the live streams (exactly its own).
pub(super) fn finish(owner: &Owner, writer: &Arc<Mutex<Writer>>) {
    if let Ok(writer) = writer.lock() { owner.sockets.gone(&writer); }
}
