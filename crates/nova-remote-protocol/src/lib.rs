// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wire of Remote Navision: a NovaOS server without a GPU keeps the
//! state (windows, agents, programs), and a client on another machine
//! (macOS first) draws the whole interface itself and sends input back
//! (`docs/REMOTE.md`). This crate holds only what both sides must agree on:
//! the messages and how they are framed. It has no networking, no async
//! runtime and no knowledge of Wayland or of the GPU; the server
//! (`nova-remoted`) and the client put it on QUIC streams and datagrams.
//!
//! One connection carries several channels ([`channel::Channel`]), each on
//! its own QUIC stream or as datagrams, so that a burst of window pixels
//! never queues a key press behind it:
//!
//! ```text
//! client                                   server
//!   ── control: Hello ───────────────────────→
//!   ←─────────────────────── control: Welcome ──
//!   ── input: Key / Button (reliable) ───────→
//!   ── pointer: Pointer / Scroll (datagrams) ─→
//!   ←────────── surfaces: Tiles per window ────
//!   ── surfaces: Presented / Visible ─────────→   frame callbacks, occlusion
//! ```
//!
//! Messages are CBOR with named fields: a field added later is
//! `#[serde(default)]`, a field an old peer does not know is ignored, and a
//! message of a kind it does not know is skipped whole
//! ([`wire::Error::Unknown`]) without breaking the frames after it.
//! Versions are negotiated in the handshake ([`hello`]).

pub mod audio;
pub mod blob;
pub mod channel;
pub mod control;
pub mod hello;
pub mod input;
pub mod scene;
pub mod surface;
pub mod wire;

pub use blob::BlobId;
pub use channel::{Channel, StreamHead};
pub use control::{ClientControl, Leave, ServerControl};
pub use hello::{Answer, Attach, Auth, Hello, Peer, Refusal, Screen, Welcome, PROTOCOL_VERSION};
pub use input::{Axis, Input, Key, Motions, PointerMotion, ScrollSource};
pub use surface::{Encoding, Rect, SurfaceId, SurfaceUpdate, Tile};
pub use wire::{Error, Frames};

/// The ALPN name of the QUIC connection: a server that does not speak it
/// refuses the TLS handshake before a byte of the protocol is sent.
pub const ALPN: &[u8] = b"nova-remote/1";
