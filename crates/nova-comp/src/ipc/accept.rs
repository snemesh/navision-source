// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the control socket's clients come from: its listeners, the
//! socket of `nova-ctl` and scripts and the one of sandboxed agents
//! (`crate::agent::folder`), whose every client is an agent's. Both sit
//! in the event loop and wake it only when a client connects.

use super::{Client, Conn, MAX_AGENT_CLIENTS, MAX_CLIENTS};
use crate::state::NovaState;
use smithay::reexports::calloop::{
    channel,
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, Mode, PostAction,
};
use std::{collections::VecDeque, io, os::unix::net::UnixStream, path::Path, rc::Rc, time::Duration};

/// Which listener a client came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Door {
    /// The control socket of the user's programs.
    Own,
    /// The agents' control socket: [`super::agent::refusal`] applies.
    Agent,
}

impl NovaState {
    /// Open the control socket, named after the Wayland socket so that
    /// every compositor has its own. Without it the desktop works on, it
    /// just cannot be driven from outside.
    pub fn start_ipc(&mut self) {
        let path = nova_ipc::socket_path_for(Some(&self.socket_name));
        self.listen_ipc(&path, Door::Own);
        let (sender, replies) = channel::channel();
        let inserted = self.loop_handle.insert_source(replies, |event, _, state| {
            if let channel::Event::Msg((id, msg)) = event {
                state.ipc_reply(id, msg);
            }
        });
        match inserted {
            Ok(_) => self.ipc.replies = Some(sender),
            Err(err) => tracing::warn!(error = %err.error, "control socket: no screenshots"),
        }
    }

    /// Serve the control socket at `path` to clients coming through `door`.
    pub(crate) fn listen_ipc(&mut self, path: &Path, door: Door) {
        let listener = match nova_ipc::Listener::bind(path) {
            Ok(listener) => listener,
            Err(err) => {
                tracing::warn!(%err, path = %path.display(), ?door, "no control socket");
                return;
            }
        };
        let source = Generic::new(listener, Interest::READ, Mode::Level);
        match self.loop_handle.insert_source(source, move |_, listener, state| Ok(state.accept_ipc(listener, door))) {
            Ok(token) => {
                match door {
                    Door::Own => self.ipc.listener = Some(token),
                    Door::Agent => self.ipc.agent_listener = Some(token),
                }
                tracing::info!(path = %path.display(), ?door, "control socket ready");
            }
            Err(err) => tracing::warn!(error = %err.error, ?door, "no control socket"),
        }
    }

    fn accept_ipc(&mut self, listener: &nova_ipc::Listener, door: Door) -> PostAction {
        loop {
            match listener.accept() {
                Ok(stream) => self.add_ipc_client(stream, door),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return PostAction::Continue,
                Err(err) if matches!(err.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted) => {}
                Err(err) => {
                    // Out of descriptors or memory: the listener stays
                    // readable, so pause it rather than spin.
                    tracing::warn!(%err, ?door, "control socket: cannot accept, pausing for a second");
                    let resume = self.loop_handle.insert_source(Timer::from_duration(Duration::from_secs(1)), move |_, _, state| {
                        let token = match door {
                            Door::Own => state.ipc.listener,
                            Door::Agent => state.ipc.agent_listener,
                        };
                        if let Some(token) = token {
                            let _ = state.loop_handle.enable(&token);
                        }
                        TimeoutAction::Drop
                    });
                    return if resume.is_ok() { PostAction::Disable } else { PostAction::Continue };
                }
            }
        }
    }

    fn add_ipc_client(&mut self, stream: UnixStream, door: Door) {
        let agents = self.ipc.clients.values().filter(|c| c.door == Door::Agent).count();
        if self.ipc.clients.len() >= MAX_CLIENTS || (door == Door::Agent && agents >= MAX_AGENT_CLIENTS) {
            tracing::warn!(?door, "control socket: too many clients, refusing one");
            return;
        }
        let id = self.ipc.next_id;
        self.ipc.next_id += 1;
        // Who is at the other end, as the kernel says: the Settings app's
        // window is found by it (`settings_watch`).
        let pid = smithay::reexports::rustix::net::sockopt::socket_peercred(&stream).ok().map(|c| c.pid.as_raw_nonzero().get() as u32);
        let stream = Rc::new(stream);
        // Edge-triggered: woken when the client sends something or its
        // socket takes more after being full, so an idle or slow client
        // costs nothing.
        let source = Generic::new(stream.clone(), Interest::BOTH, Mode::Edge);
        match self.loop_handle.insert_source(source, move |ready, _, state| Ok(state.serve_ipc(id, ready))) {
            Ok(token) => {
                tracing::debug!(client = id, ?door, "control socket: client connected");
                let client = Client { conn: Conn::new(stream), token, subscribed: false, queue: VecDeque::new(), waiting: false, door, pid, settings: None, hits: Default::default() };
                self.ipc.clients.insert(id, client);
            }
            Err(err) => tracing::warn!(error = %err.error, "control socket: cannot watch a client"),
        }
    }
}
