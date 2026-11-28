// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One fresh TLS1.3 connection, locally derived binding and ONE unsigned fixture probe; no application auth.
use super::{EPOCH, NAME, PROFILE, Result, certs::Certificates, fail, policy::{Declaration, PinnedVerifier}};
use rustls::{ClientConfig, ClientConnection, Connection, HandshakeKind, ProtocolVersion, RootCertStore, ServerConfig,
    ServerConnection, client::{Resumption, WebPkiServerVerifier}, pki_types::{ServerName, UnixTime}};
use std::{io::{Read, Write}, net::Shutdown, os::unix::net::UnixStream, sync::Arc, time::Duration};

pub(crate) const EXPORTER_LABEL: &[u8] = b"EXPORTER-Channel-Binding";
pub(crate) const MARKER: &[u8] = b"fixture-intent-payload";
const PROBE_SIZE: usize = 33 + MARKER.len();
#[derive(Debug)]
struct FixtureClock;
impl rustls::time_provider::TimeProvider for FixtureClock {
    fn current_time(&self) -> Option<UnixTime> { Some(UnixTime::since_unix_epoch(Duration::from_secs(1_800_000_000))) }
}
#[derive(Debug)]
struct NoTickets;
impl rustls::server::ProducesTickets for NoTickets {
    fn enabled(&self) -> bool { false }
    fn lifetime(&self) -> u32 { 0 }
    fn encrypt(&self, _: &[u8]) -> Option<Vec<u8>> { None }
    fn decrypt(&self, _: &[u8]) -> Option<Vec<u8>> { None }
}
pub(crate) fn client_config(certs: &Certificates, declaration: &Declaration, epoch: &str) -> Result<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = RootCertStore::empty(); roots.add(certs.ca.clone()).map_err(|_| fail("fixture CA"))?;
    let standard = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(|_| fail("verifier"))?;
    let pin = declaration.verify(epoch, &certs.spki)?;
    let mut cfg = ClientConfig::builder_with_provider(provider).with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| fail("TLS13 required"))?.dangerous().with_custom_certificate_verifier(Arc::new(PinnedVerifier::new(standard, pin)))
        .with_no_client_auth();
    cfg.resumption = Resumption::disabled(); cfg.enable_early_data = false;
    cfg.alpn_protocols = vec![PROFILE.as_bytes().to_vec()]; cfg.time_provider = Arc::new(FixtureClock);
    cfg.key_log = Arc::new(rustls::NoKeyLog {}); cfg.enable_secret_extraction = false;
    Ok(cfg)
}
pub(crate) fn server_config(certs: &Certificates) -> Result<ServerConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = ServerConfig::builder_with_provider(provider).with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| fail("TLS13 required"))?.with_no_client_auth()
        .with_single_cert(vec![certs.leaf.clone()], certs.private.clone_key()).map_err(|_| fail("certificate/key"))?;
    cfg.session_storage = Arc::new(rustls::server::NoServerSessionStorage {}); cfg.ticketer = Arc::new(NoTickets);
    cfg.send_tls13_tickets = 0; cfg.max_early_data_size = 0;
    cfg.alpn_protocols = vec![PROFILE.as_bytes().to_vec()]; cfg.time_provider = Arc::new(FixtureClock);
    cfg.key_log = Arc::new(rustls::NoKeyLog {}); cfg.enable_secret_extraction = false;
    Ok(cfg)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode { Intent = 1, Ceremony = 2 }
#[derive(Debug)]
pub(crate) struct Report { pub exporter: [u8;32], pub accepted: usize, pub clean_close: bool, pub full_handshake: bool }
type WriteGuard = Arc<dyn Fn(&[u8])->Result<usize> + Send + Sync>;
struct GuardIo<'a> { socket:&'a mut UnixStream, guard:&'a Option<WriteGuard> }
impl Read for GuardIo<'_> {fn read(&mut self,bytes:&mut [u8])->Result<usize> {self.socket.read(bytes)}}
impl Write for GuardIo<'_> {
    fn write(&mut self,bytes:&[u8])->Result<usize> {match self.guard {Some(guard)=>guard(bytes),None=>self.socket.write(bytes)}}
    fn flush(&mut self)->Result<()> {self.socket.flush()}
}
pub(crate) struct Channel { pub tls: Connection, socket: UnixStream, ready: bool, guard:Option<WriteGuard>, pub exporter: Option<[u8;32]> }
impl Channel {
    pub fn client(socket: UnixStream, config: Arc<ClientConfig>) -> Result<Self> {
        let tls = ClientConnection::new(config, ServerName::try_from(NAME).unwrap().to_owned()).map_err(|_| fail("client config"))?;
        Ok(Self { tls: Connection::Client(tls), socket, ready: false, guard:None, exporter: None })
    }
    pub fn owner(socket: UnixStream, config: Arc<ServerConfig>) -> Result<Self> {
        let tls = ServerConnection::new(config).map_err(|_| fail("server config"))?;
        Ok(Self { tls: Connection::Server(tls), socket, ready: false, guard:None, exporter: None })
    }
    pub fn guard(&mut self,guard:WriteGuard) {self.guard=Some(guard);}
    fn progress(&mut self)->Result<()> {
        self.tls.complete_io(&mut GuardIo {socket:&mut self.socket,guard:&self.guard})?;Ok(())
    }
    pub fn handshake(&mut self) -> Result<()> {
        while self.tls.is_handshaking() { self.progress()?; }
        self.flush()?;
        if self.tls.protocol_version() != Some(ProtocolVersion::TLSv1_3) || self.tls.handshake_kind() != Some(HandshakeKind::Full)
            || self.tls.alpn_protocol() != Some(PROFILE.as_bytes()) {
            return Err(fail("protocol/profile/full-handshake mismatch"));
        }
        let early_accepted = match &mut self.tls {
            Connection::Client(c) => c.is_early_data_accepted(), Connection::Server(s) => s.early_data().is_some(),
        };
        if early_accepted { return Err(fail("early application data is unsupported")); }
        let exporter = self.tls.export_keying_material([0;32], EXPORTER_LABEL, Some(&[])).map_err(|_| fail("exporter"))?;
        self.exporter = Some(exporter); self.ready = true; Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        while self.tls.wants_write() { if self.tls.write_tls(&mut GuardIo {socket:&mut self.socket,guard:&self.guard})? == 0 { return Err(fail("TLS write zero")); } }
        Ok(())
    }
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        if !self.ready { let _ = self.socket.shutdown(Shutdown::Both); return Err(fail("app data before adapter readiness")); }
        // rustls buffers at most 64 KiB of plaintext by default: hand it over in record-sized pieces, flushing each.
        for piece in bytes.chunks(16 * 1024) { self.tls.writer().write_all(piece)?; self.flush()?; }
        Ok(())
    }
    pub fn read_exact(&mut self, bytes: &mut [u8]) -> Result<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            match self.tls.reader().read(&mut bytes[offset..]) {
                Ok(0) => return Err(fail("TLS closed before complete fixture result")),
                Ok(n) => offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => { self.progress()?; }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    pub fn expect_clean_end(&mut self) -> Result<()> {
        loop {
            match self.tls.reader().read(&mut [0;1]) {
                Ok(0) => return Ok(()), Ok(_) => return Err(fail("second intent/trailing application data")),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => { self.progress()?; }
                Err(e) => return Err(e),
            }
        }
    }
    pub fn close(&mut self) -> Result<()> { self.ready = false; self.tls.send_close_notify(); self.flush() }
    pub fn client_probe(mut self, mode: Mode, replay: Option<[u8;32]>, pipeline_second: bool) -> Result<Report> {
        self.handshake()?;
        let exporter = self.exporter.unwrap(); let mut owner = [0;32]; self.read_exact(&mut owner)?;
        if owner != exporter { return Err(fail("forwarded/substituted owner exporter")); }
        let bytes = probe(mode, replay.unwrap_or(exporter)); self.send(&bytes)?;
        if pipeline_second { self.send(&bytes)?; }
        let mut result = [0;2]; self.read_exact(&mut result)?;
        if result != *b"OK" { return Err(fail("fixture result")); }
        self.expect_clean_end()?; self.close()?;
        Ok(Report { exporter, accepted: 1, clean_close: true, full_handshake: true })
    }
    pub fn owner_probe(mut self, observed: &std::sync::atomic::AtomicUsize) -> Result<Report> {
        self.handshake()?; let exporter = self.exporter.unwrap();
        // Owner speaks first. Buffered application plaintext before this TLS probe is forbidden by this fixture adapter.
        match self.tls.reader().read(&mut [0;1]) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            _ => return Err(fail("application data before owner ready probe")),
        }
        self.send(&exporter)?; let mut bytes = vec![0;PROBE_SIZE]; self.read_exact(&mut bytes)?;
        if ![Mode::Intent as u8, Mode::Ceremony as u8].contains(&bytes[0]) || bytes[1..33] != exporter || bytes[33..] != *MARKER {
            self.close()?; return Err(fail("fixture mode/local exporter/payload mismatch"));
        }
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst); self.send(b"OK")?; self.close()?;
        self.expect_clean_end()?;
        Ok(Report { exporter, accepted: 1, clean_close: true, full_handshake: true })
    }
}
impl Drop for Channel { fn drop(&mut self) { let _ = self.socket.shutdown(Shutdown::Both); } }
pub(crate) fn probe(mode: Mode, exporter: [u8;32]) -> Vec<u8> { [vec![mode as u8], exporter.to_vec(), MARKER.to_vec()].concat() }
pub(crate) fn configs() -> (Arc<ClientConfig>, Arc<ServerConfig>) {
    let certs = Certificates::make(super::certs::Kind::Valid);
    (Arc::new(client_config(&certs, &Declaration::valid(&certs.spki), EPOCH).unwrap()), Arc::new(server_config(&certs).unwrap()))
}
