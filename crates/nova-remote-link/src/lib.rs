// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The connection of Remote Navision (`docs/REMOTE.md`) as both sides use
//! it: the server (`nova-remoted`) and the client (`Remote Navision.app`).
//! QUIC (quinn) with TLS 1.3 only and ALPN [`nova_remote_protocol::ALPN`];
//! the server's certificate is self-signed and the client pins its SHA-256
//! fingerprint, which it got over SSH from `nova-remote attach`
//! ([`nova_remote_protocol::hello::Attach`]), as mosh hands its key over
//! SSH. No certificate authority, no password on the new connection.
//!
//! Channels ([`nova_remote_protocol::channel`]) are QUIC streams that
//! start with a [`StreamHead`] and carry framed CBOR
//! ([`nova_remote_protocol::wire`]); pointer motion goes in datagrams.
//! The protocol crate says which side opens which channel; this crate
//! only opens, accepts, reads and writes them:
//!
//! - [`cert`]: the server's identity (made once, kept on disk) and the
//!   client's verifier that accepts exactly the pinned certificate;
//! - [`stream`]: a channel's sending and receiving halves, its head and
//!   priority;
//! - [`server`] and [`client`]: endpoints, the handshake on the control
//!   channel, and the transport's timers.
//!
//! Where it comes from: pinning a self-signed certificate by fingerprint
//! is what Syncthing and the QUIC examples of quinn do for peers without a
//! CA; the SSH bootstrap is mosh's (`mosh-server` prints `MOSH CONNECT
//! port key`).

pub mod cert;
pub mod client;
pub mod server;
pub mod stream;
mod transport;

pub use client::Client;
/// The QUIC library, for its types in this crate's API.
pub use quinn;
pub use server::{Pending, Peer};
pub use nova_remote_protocol::{Channel, StreamHead};
pub use stream::{Incoming, Receiver, Sender};

/// What can go wrong on a connection.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("connecting: {0}")]
    Connect(#[from] quinn::ConnectError),
    #[error("connection: {0}")]
    Connection(#[from] quinn::ConnectionError),
    #[error("writing: {0}")]
    Write(#[from] quinn::WriteError),
    #[error("reading: {0}")]
    Read(#[from] quinn::ReadError),
    #[error("datagram: {0}")]
    Datagram(#[from] quinn::SendDatagramError),
    #[error("message: {0}")]
    Wire(#[from] nova_remote_protocol::Error),
    #[error("TLS: {0}")]
    Tls(#[from] rustls::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the peer {0}")]
    Protocol(String),
}
