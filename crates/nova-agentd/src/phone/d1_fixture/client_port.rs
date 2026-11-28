// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The nova-phone client adapter's ports over the actual fixture TLS channel and public fixture device key.
use super::*;
use super::gateway::{send, receive};
use nova_phone::app::client::{Connection, Device, Fresh, Signer};
use tls::adapter::Channel;

/// One handshaken TLS connection; the exporter is the one THIS end derived.
pub(crate) struct Tls(Channel);
impl Tls {
    pub fn open(mut channel: Channel) -> io::Result<Self> { channel.handshake()?; Ok(Self(channel)) }
}
impl Connection for Tls {
    fn exporter(&self) -> Id { self.0.exporter.expect("handshaken") }
    fn send(&mut self, frame: &Signed) -> io::Result<()> { send(&mut self.0, frame) }
    fn receive(&mut self) -> io::Result<Signed> { receive(&mut self.0) }
    fn end(&mut self) -> io::Result<()> { self.0.expect_clean_end()?; self.0.close() }
}
pub(crate) struct Keys;
impl Signer for Keys {
    fn sign(&self, d: Document) -> nova_phone::app::Result<Signed> { Ok(keys::sign(d)) }
    fn decide(&self, d: Document, _: &Card, _: &Answer) -> nova_phone::app::Result<Signed> { Ok(keys::sign(d)) }
    fn approve(&self, d: Document, _: &Intent) -> nova_phone::app::Result<Signed> { Ok(keys::sign(d)) }
}
pub(crate) struct Rng;
impl Fresh for Rng { fn fresh(&mut self) -> Id { fresh() } }
pub(crate) fn device(grant: u64) -> Device { keys::pinned(grant) }
