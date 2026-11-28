// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp-security-context-v1: how a sandbox (Flatpak) lets its apps in. The
//! sandbox hands NovaOS a listening socket; every client that connects
//! through it carries the sandbox's context in its [`ClientState`] and does
//! not see the privileged globals ([`super::privilege`]). The listener sits
//! in the event loop and wakes it only when a client connects; it goes away
//! when the sandbox closes its close fd, or when the socket it sent cannot
//! accept.

use super::privilege::privileged;
use crate::state::{ClientState, NovaState};
use smithay::{
    reexports::{
        calloop::{self, EventSource, Poll, PostAction, Readiness, Token, TokenFactory},
        wayland_server::DisplayHandle,
    },
    wayland::security_context::{SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState},
};
use std::{convert::Infallible, os::unix::net::UnixStream};

/// The manager global. Clients of a sandbox do not see it: no sandbox in a sandbox.
pub fn global(dh: &DisplayHandle) -> SecurityContextState {
    SecurityContextState::new::<NovaState, _>(dh, privileged)
}

impl SecurityContextHandler for NovaState {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        tracing::info!(engine = ?context.sandbox_engine, app_id = ?context.app_id, "sandbox listener");
        let inserted = self.loop_handle.insert_source(Listener(source), move |stream, _, state| {
            let data = ClientState { sandbox: Some(context.clone().into()), ..ClientState::default() };
            if let Err(err) = crate::programs::wire::insert(&mut state.dh, stream, data) {
                tracing::warn!(?err, "rejecting sandboxed client");
            }
        });
        if let Err(err) = inserted {
            // Not a socket epoll can watch: the sandbox's clients cannot connect.
            tracing::warn!(err = %err.error, "unusable sandbox listener");
        }
    }
}
smithay::delegate_security_context!(NovaState);

/// Smithay's listener, except that a socket that fails to accept (the
/// sandbox sent one that is not listening) drops the listener instead of
/// ending the event loop with the error.
struct Listener(SecurityContextListenerSource);

impl EventSource for Listener {
    type Event = UnixStream;
    type Metadata = ();
    type Ret = ();
    type Error = Infallible;

    fn process_events<F>(&mut self, readiness: Readiness, token: Token, callback: F) -> Result<PostAction, Infallible>
    where
        F: FnMut(UnixStream, &mut ()),
    {
        Ok(self.0.process_events(readiness, token, callback).unwrap_or_else(|err| {
            tracing::warn!(%err, "sandbox listener failed, closing it");
            PostAction::Remove
        }))
    }

    fn register(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.0.register(poll, tokens)
    }

    fn reregister(&mut self, poll: &mut Poll, tokens: &mut TokenFactory) -> calloop::Result<()> {
        self.0.reregister(poll, tokens)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.0.unregister(poll)
    }
}
