// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's side of `tls` for the owner's tests: a rustls client that pins only the SHA-256 of the presented
//! certificate's SPKI and offers the released ALPN, as the contract tells the real client (`nova_phone::transport`),
//! and the nova-phone client adapter's `Connection` over it. Test-only.
use nova_phone::{app::{client::Connection, decode, encode, Id, Signed}, transport::{ALPN, EXPORTER_LABEL}};
use rustls::{client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}, pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use std::{io::{self, Read, Write}, net::Shutdown, os::unix::net::UnixStream, sync::Arc};

/// Only the SPKI digest of the leaf counts: no CA, no name, no validity dates.
#[derive(Debug)]
pub(crate) struct Pin(pub Id);
impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, leaf: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime)
        -> Result<ServerCertVerified, rustls::Error> {
        let spki = ParsedCertificate::try_from(leaf)?.subject_public_key_info();
        if nova_phone::app::digest(spki.as_ref()) == self.0 { Ok(ServerCertVerified::assertion()) } else { Err(rustls::Error::General("pin".into())) }
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2".into()))
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &rustls::crypto::ring::default_provider().signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { vec![SignatureScheme::ECDSA_NISTP256_SHA256] }
}

pub(crate) fn config(pin: Id, alpn: &[u8]) -> Arc<ClientConfig> {
    let mut c = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13]).expect("TLS 1.3").dangerous().with_custom_certificate_verifier(Arc::new(Pin(pin)))
        .with_no_client_auth();
    c.alpn_protocols = vec![alpn.to_vec()];
    c.enable_early_data = false;
    Arc::new(c)
}

/// A fresh P-256 transport key (PKCS#8), as the owner's key store makes one.
pub(crate) fn transport_key() -> Vec<u8> {
    ring::signature::EcdsaKeyPair::generate_pkcs8(&ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING, &ring::rand::SystemRandom::new())
        .expect("P-256 key").as_ref().to_vec()
}

/// One handshaken phone connection.
pub(crate) struct Phone { tls: StreamOwned<ClientConnection, UnixStream>, exporter: Id }

impl Phone {
    pub fn open(socket: UnixStream, config: Arc<ClientConfig>) -> io::Result<Self> {
        let conn = ClientConnection::new(config, ServerName::try_from("navision-connect.invalid").expect("name")).map_err(io::Error::other)?;
        let mut tls = StreamOwned::new(conn, socket);
        while tls.conn.is_handshaking() { tls.conn.complete_io(&mut tls.sock)?; }
        if tls.conn.alpn_protocol() != Some(ALPN) { return Err(io::Error::other("ALPN")); }
        let exporter = tls.conn.export_keying_material([0; 32], EXPORTER_LABEL, Some(&[])).map_err(io::Error::other)?;
        Ok(Self { tls, exporter })
    }
}

impl Phone {
    /// The raw TLS stream, for tests that write frames by hand.
    pub fn stream_for_tests(&mut self) -> &mut StreamOwned<ClientConnection, UnixStream> { &mut self.tls }
}

impl Connection for Phone {
    fn exporter(&self) -> Id { self.exporter }
    fn send(&mut self, frame: &Signed) -> io::Result<()> {
        let body = encode(frame).map_err(io::Error::other)?;
        self.tls.write_all(&(body.len() as u32).to_be_bytes())?;
        self.tls.write_all(&body)?;
        self.tls.flush()
    }
    fn receive(&mut self) -> io::Result<Signed> {
        let mut header = [0; 4];
        self.tls.read_exact(&mut header)?;
        let n = super::frame::length(header, super::frame::MAX_ENCODED).map_err(|r| io::Error::other(format!("{r:?}")))?;
        let mut body = vec![0; n];
        self.tls.read_exact(&mut body)?;
        decode(&body).map_err(io::Error::other)
    }
    fn end(&mut self) -> io::Result<()> {
        let mut rest = [0; 1];
        match self.tls.read(&mut rest)? { 0 => {} _ => return Err(io::Error::other("data after the answer")) }
        self.tls.conn.send_close_notify();
        self.tls.flush()
    }
}

impl Drop for Phone { fn drop(&mut self) { let _ = self.tls.sock.shutdown(Shutdown::Both); } }
