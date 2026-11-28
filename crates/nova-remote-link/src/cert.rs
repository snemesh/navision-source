// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's identity and how the client checks it. The server makes a
//! self-signed certificate once and keeps it (`nova-remoted` stores it in
//! its state folder, readable by the user only), so its fingerprint stays
//! the same across restarts and a client that pinned it reconnects. The
//! client accepts exactly the certificate whose SHA-256 it was given over
//! SSH; the TLS handshake still proves the server holds its key.

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    CertificateError, DigitallySignedStruct, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The server's certificate and key, DER.
#[derive(Clone)]
pub struct Identity {
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the key, not even in a log.
        write!(f, "Identity({})", fingerprint(&self.cert))
    }
}

impl Identity {
    /// A new self-signed certificate for `host`.
    pub fn generate(host: &str) -> Result<Self, rcgen::Error> {
        let made = rcgen::generate_simple_self_signed(vec![host.to_string(), "nova-remote".to_string()])?;
        Ok(Self { cert: made.cert.der().to_vec(), key: made.key_pair.serialize_der() })
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert)
    }

    pub(crate) fn chain(&self) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
        (vec![CertificateDer::from(self.cert.clone())], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone())))
    }
}

/// SHA-256 of a certificate's DER, lowercase hex: what `nova-remote
/// attach` prints and the client pins.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect()
}

/// The crypto both sides use: ring, TLS 1.3 only.
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Accepts the one certificate whose fingerprint it was given.
#[derive(Debug)]
pub(crate) struct Pinned {
    fingerprint: String,
    algorithms: WebPkiSupportedAlgorithms,
}

impl Pinned {
    pub fn new(fingerprint: &str) -> Self {
        Self { fingerprint: fingerprint.trim().to_ascii_lowercase(), algorithms: provider().signature_verification_algorithms }
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if fingerprint(end_entity) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_sha256_hex() {
        let id = Identity::generate("host").unwrap();
        let f = id.fingerprint();
        assert_eq!(f.len(), 64);
        assert!(f.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert_ne!(f, Identity::generate("host").unwrap().fingerprint(), "a new key every time");
        assert!(!format!("{id:?}").contains(&format!("{:?}", &id.key[..8])), "the key stays out of logs");
    }

    #[test]
    fn only_the_pinned_certificate_passes() {
        let (a, b) = (Identity::generate("a").unwrap(), Identity::generate("b").unwrap());
        let pinned = Pinned::new(&a.fingerprint().to_uppercase());
        let name = ServerName::try_from("nova-remote").unwrap();
        let ok = pinned.verify_server_cert(&CertificateDer::from(a.cert.clone()), &[], &name, &[], UnixTime::now());
        assert!(ok.is_ok());
        let bad = pinned.verify_server_cert(&CertificateDer::from(b.cert.clone()), &[], &name, &[], UnixTime::now());
        assert!(bad.is_err());
    }
}
