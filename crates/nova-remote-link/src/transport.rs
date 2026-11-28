// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The transport's timers and buffers, the same on both sides.

use std::{sync::Arc, time::Duration};

/// A keep-alive while a connection is open. Why: QUIC with nothing to say
/// sends nothing, and home routers forget a UDP mapping after about 30 s of
/// silence (RFC 4787 asks for two minutes; many give 30 s), after which the
/// server's packets no longer reach the client. It runs only while a
/// connection exists: a server without a client has no connection and no
/// timer (the one deliberate exception to "nothing ticks", CLAUDE.md rule 2,
/// because a connection that a NAT dropped silently cannot be noticed by
/// either side until it is too late). The cost is one small packet each way.
pub const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// A connection that hears nothing for this long is gone. Why: after the
/// path dies (the laptop's lid closed, Wi-Fi lost), the server must stop
/// encoding for it and hold the windows' frame callbacks, and the client
/// must say it is reconnecting. What it cuts: a connection that missed six
/// keep-alives in a row: the network is gone, not slow (a loaded server
/// answers keep-alives from quinn's own task in milliseconds). Nothing is
/// lost when it fires: the session goes on on the server, the client
/// reconnects with its ticket and gets every window back. The person sees
/// "reconnecting" in the client.
pub const IDLE: Duration = Duration::from_secs(30);

/// Datagrams waiting to be read: pointer motion only, about 40 bytes each,
/// and an old one is worthless once a newer one arrives; 64 KiB is over a
/// thousand motions, far more than a reader that keeps up ever holds.
const DATAGRAMS: usize = 64 << 10;

pub(crate) fn config() -> Arc<quinn::TransportConfig> {
    let mut t = quinn::TransportConfig::default();
    t.keep_alive_interval(Some(KEEP_ALIVE));
    t.max_idle_timeout(Some(quinn::IdleTimeout::try_from(IDLE).expect("30 s is a valid QUIC idle timeout")));
    t.datagram_receive_buffer_size(Some(DATAGRAMS));
    // One stream per window: a desktop with many windows opens many.
    t.max_concurrent_bidi_streams(1024_u32.into());
    Arc::new(t)
}
