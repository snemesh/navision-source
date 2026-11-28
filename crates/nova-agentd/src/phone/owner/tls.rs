// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's TLS 1.3 end of one phone connection (`nova_phone::transport`): a self-signed certificate over the
//! owner's ECDSA P-256 transport key — the phone checks only that its SPKI digest equals the declaration's — a full
//! handshake with the released ALPN, no tickets, resumption or early data, the RFC 9266 exporter as the channel, and
//! frames bounded by `frame::length` before any body is read. Every byte after admission can be routed through a
//! guard (the gate's `Writer`), so a cut binding writes nothing more.
use super::frame::{self, FrameRefusal};
use nova_phone::{app::{decode, encode, Id, Signed}, transport::{ALPN, EXPORTER_LABEL, EXPORTER_LEN}};
use rustls::{pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer}, Connection, HandshakeKind, ProtocolVersion, ServerConfig,
    ServerConnection};
use std::{io::{self, Read, Write}, net::Shutdown, os::unix::net::UnixStream, sync::Arc};

/// The name in the certificate. Not checked by the phone (it pins the SPKI); `.invalid` so it never resolves.
const NAME: &str = "navision-connect.invalid";

fn fail(reason: impl std::fmt::Display) -> io::Error { io::Error::other(reason.to_string()) }

/// The server side every connection of this owner shares, and the digest the declaration must carry.
pub(crate) struct Transport { pub config: Arc<ServerConfig>, pub spki: Id }

impl Transport {
    /// From the transport key (PKCS#8, ECDSA P-256): a self-signed leaf, TLS 1.3 only, stateless (no tickets, no
    /// session cache), no early data, the released ALPN.
    pub fn new(pkcs8: &[u8]) -> io::Result<Self> {
        let key = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(pkcs8.to_vec()), &rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|_| fail("transport key is not ECDSA P-256 PKCS#8"))?;
        let mut params = rcgen::CertificateParams::new(vec![NAME.into()]).map_err(fail)?;
        params.not_before = rcgen::date_time_ymd(2026, 1, 1);
        params.not_after = rcgen::date_time_ymd(2126, 1, 1);
        let leaf = params.self_signed(&key).map_err(fail)?;
        let spki = nova_phone::app::digest(&key.public_key_der());
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider).with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| fail("TLS 1.3 required"))?.with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(leaf.der().to_vec())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8.to_vec())))
            .map_err(|_| fail("certificate/key"))?;
        config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        config.send_tls13_tickets = 0;
        config.max_early_data_size = 0;
        config.alpn_protocols = vec![ALPN.to_vec()];
        config.key_log = Arc::new(rustls::NoKeyLog {});
        config.enable_secret_extraction = false;
        Ok(Self { config: Arc::new(config), spki })
    }
}

/// A write hook: the bytes TLS wants on the socket, or why they may not go.
pub(crate) type WriteGuard = Arc<dyn Fn(&[u8]) -> io::Result<usize> + Send + Sync>;

struct Io<'a> { socket: &'a mut UnixStream, guard: &'a Option<WriteGuard> }
impl Read for Io<'_> { fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.socket.read(bytes) } }
impl Write for Io<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.guard { Some(guard) => guard(bytes), None => self.socket.write(bytes) }
    }
    fn flush(&mut self) -> io::Result<()> { self.socket.flush() }
}

/// One connection from the relay's door, owner side.
pub(crate) struct Channel { tls: Connection, socket: UnixStream, ready: bool, guard: Option<WriteGuard>, exporter: Option<[u8; EXPORTER_LEN]> }

impl Channel {
    pub fn new(socket: UnixStream, transport: &Transport) -> io::Result<Self> {
        let tls = ServerConnection::new(transport.config.clone()).map_err(|_| fail("server config"))?;
        Ok(Self { tls: Connection::Server(tls), socket, ready: false, guard: None, exporter: None })
    }

    /// Routes every later TLS write through `guard`.
    pub fn guard(&mut self, guard: WriteGuard) { self.guard = Some(guard); }

    fn progress(&mut self) -> io::Result<()> {
        self.tls.complete_io(&mut Io { socket: &mut self.socket, guard: &self.guard }).map(drop)
    }

    /// The full TLS 1.3 handshake with the released ALPN and no early data; returns the channel's exporter.
    pub fn handshake(&mut self) -> io::Result<[u8; EXPORTER_LEN]> {
        while self.tls.is_handshaking() { self.progress()?; }
        self.flush()?;
        if self.tls.protocol_version() != Some(ProtocolVersion::TLSv1_3) || self.tls.handshake_kind() != Some(HandshakeKind::Full)
            || self.tls.alpn_protocol() != Some(ALPN) {
            return Err(fail("protocol, ALPN or full handshake mismatch"));
        }
        if let Connection::Server(s) = &mut self.tls { if s.early_data().is_some() { return Err(fail("early data refused")); } }
        let exporter = self.tls.export_keying_material([0; EXPORTER_LEN], EXPORTER_LABEL, Some(&[])).map_err(|_| fail("exporter"))?;
        self.exporter = Some(exporter);
        self.ready = true;
        Ok(exporter)
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.tls.wants_write() {
            if self.tls.write_tls(&mut Io { socket: &mut self.socket, guard: &self.guard })? == 0 { return Err(fail("TLS write zero")); }
        }
        Ok(())
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.ready { return Err(fail("application data before the handshake")); }
        // rustls buffers at most 64 KiB of plaintext: record-sized pieces, each flushed.
        for piece in bytes.chunks(16 * 1024) { self.tls.writer().write_all(piece)?; self.flush()?; }
        Ok(())
    }

    fn read_exact(&mut self, bytes: &mut [u8]) -> io::Result<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            match self.tls.reader().read(&mut bytes[offset..]) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS closed inside a frame")),
                Ok(n) => offset += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => self.progress()?,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// One frame's body: the header is refused by `frame::length` (zero, over `max`) before the body is read.
    pub fn read_frame(&mut self, max: usize) -> io::Result<Vec<u8>> {
        let mut header = [0; 4];
        self.read_exact(&mut header)?;
        let n = frame::length(header, max).map_err(|r: FrameRefusal| fail(format!("frame refused: {r:?}")))?;
        let mut body = vec![0; n];
        self.read_exact(&mut body)?;
        Ok(body)
    }

    /// Plaintext already decrypted and not read yet (a whole next frame may wait here, unseen by `poll`).
    pub fn buffered(&mut self) -> io::Result<bool> {
        self.tls.process_new_packets().map(|s| s.plaintext_bytes_to_read() > 0).map_err(|e| fail(format!("TLS: {e}")))
    }

    pub fn write_frame(&mut self, body: &[u8]) -> io::Result<()> {
        let n = u32::try_from(body.len()).map_err(|_| fail("frame too long"))?;
        let mut bytes = Vec::with_capacity(4 + body.len());
        bytes.extend_from_slice(&n.to_be_bytes());
        bytes.extend_from_slice(body);
        self.write_all(&bytes)
    }

    /// A signed application document, bounded before decoding.
    pub fn receive(&mut self, max: usize) -> io::Result<Signed> { decode(&self.read_frame(max)?).map_err(fail) }

    pub fn send(&mut self, signed: &Signed) -> io::Result<()> { self.write_frame(&encode(signed).map_err(fail)?) }

    /// The peer sends nothing more: its next read is the authenticated end (`close_notify`).
    pub fn expect_clean_end(&mut self) -> io::Result<()> {
        loop {
            match self.tls.reader().read(&mut [0; 1]) {
                Ok(0) => return Ok(()),
                Ok(_) => return Err(fail("data after the last frame")),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => self.progress()?,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn close(&mut self) -> io::Result<()> {
        self.ready = false;
        self.tls.send_close_notify();
        self.flush()
    }
}

impl Drop for Channel { fn drop(&mut self) { let _ = self.socket.shutdown(Shutdown::Both); } }

impl crate::phone::serve::watch::Wire for Channel {
    fn send(&mut self, frame: &Signed) -> io::Result<()> { Channel::send(self, frame) }
    fn close(&mut self) -> io::Result<()> { Channel::close(self) }
    fn quiet(&mut self) -> bool { matches!(self.tls.reader().read(&mut [0; 1]), Err(e) if e.kind() == io::ErrorKind::WouldBlock) }
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tests;
