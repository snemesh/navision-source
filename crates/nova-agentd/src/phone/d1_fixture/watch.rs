// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed Watch over one fresh local TLS connection of the test owner: the Hub Attach in the proof's turn, then the
//! shared stream (`serve::watch`).
use super::*;
use crate::{phone::serve::watch::{stream, Streamed, Wire}, server::Client};
use nova_agent::wire::{Message, Request};
use std::{io::Read, os::unix::net::UnixStream, sync::mpsc::{Receiver, SyncSender}};
use tls::adapter::Channel;

impl Wire for Channel {
    fn send(&mut self, frame: &Signed) -> io::Result<()> { super::gateway::send(self, frame) }
    fn close(&mut self) -> io::Result<()> { Channel::close(self) }
    fn quiet(&mut self) -> bool { matches!(self.tls.reader().read(&mut [0; 1]), Err(e) if e.kind() == io::ErrorKind::WouldBlock) }
}

pub(super) struct Watch<'a> {
    pub channel: &'a mut Channel, pub client: Client, pub events: Receiver<String>, pub wake: SyncSender<String>,
    pub raw: Arc<UnixStream>, pub proof: Signed, pub local: Id,
}

impl Gateway {
    /// Serve one authorized Watch until cancellation, cutoff or a terminal frame. Returns the last released frame.
    pub(super) fn watch(&self, w: Watch) -> io::Result<Option<Signed>> {
        let intent = self.inspect(&w.proof, w.local)?;
        let Intent::Watch { target, after, budget } = &intent else { return Err(error("not Watch")) };
        // Attach one below `after`: the boundary snapshot N is replayed inclusively and must be proven, not assumed.
        let req = Request::Attach { id: target.session, after: after.saturating_sub(1) };
        let attached = self.authorize_message(&w.client, w.proof.clone(), w.local, &intent, Some(req), true)?;
        let Message::Attached { last_seq, .. } = attached else { return Err(error("Hub Attach")) };
        stream(Streamed { channel: w.channel, respond: &super::FixtureOwner, client: w.client, events: w.events, wake: w.wake,
            raw: w.raw, proof: &w.proof, after: *after,
            budget: *budget, last_seq, projection: crate::phone::serve::activity::Projection::Text })
    }
}

