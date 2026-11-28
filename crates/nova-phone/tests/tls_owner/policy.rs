// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Literal fixture declaration verification plus standard certificate validation AND extra SPKI pin.
use super::{EPOCH, PROFILE, Result, certs, fail};
use ring::signature;
use rustls::{DigitallySignedStruct, Error, SignatureScheme,
    client::{WebPkiServerVerifier, danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier}},
    pki_types::{CertificateDer, ServerName, UnixTime}, server::ParsedCertificate};
use std::sync::Arc;

const HEADER: &str = "NOVA-PHONE-ISOLATED-TLS-NOT-CANONICAL";
#[derive(Clone)]
pub(crate) struct Declaration { pub text: Vec<u8>, pub signature: Vec<u8> }
impl Declaration {
    // Test evidence document only; NOT a general signature/preimage/production codec.
    pub fn fixture(spki: &[u8], purpose: &str, profile: &str, epoch: &str) -> Self {
        let hex: String = spki.iter().map(|b| format!("{b:02x}")).collect();
        let text = format!("{HEADER}\npurpose={purpose}\nprofile={profile}\nepoch={epoch}\nspki={hex}\n").into_bytes();
        let signature = certs::root().sign(&text).as_ref().to_vec(); Self { text, signature }
    }
    pub fn valid(spki: &[u8]) -> Self { Self::fixture(spki, "owner-transport", PROFILE, EPOCH) }
    pub fn verify(&self, expected_epoch: &str, expected_spki: &[u8]) -> Result<VerifiedPin> {
        if self.text.len() > 1024 { return Err(fail("declaration budget")); }
        signature::UnparsedPublicKey::new(&signature::ED25519, certs::unhex(certs::ROOT_PUBLIC))
            .verify(&self.text, &self.signature).map_err(|_| fail("fixture root signature"))?;
        let text = std::str::from_utf8(&self.text).map_err(|_| fail("declaration UTF-8"))?;
        let lines: Vec<_> = text.split('\n').collect();
        if lines.len() != 6 || lines[0] != HEADER || lines[1] != "purpose=owner-transport"
            || lines[2] != format!("profile={PROFILE}") || lines[3] != format!("epoch={expected_epoch}") || !lines[5].is_empty() {
            return Err(fail("declaration purpose/profile/epoch/shape"));
        }
        let hex = lines[4].strip_prefix("spki=").ok_or_else(|| fail("missing SPKI"))?;
        if hex.len() != 88 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(fail("fixture SPKI encoding"));
        }
        let spki = certs::unhex(hex);
        if spki != expected_spki { return Err(fail("declaration differs from independently pinned SPKI")); }
        Ok(VerifiedPin(spki))
    }
}
#[derive(Debug)]
pub(crate) struct VerifiedPin(Vec<u8>);
#[derive(Debug)]
pub(crate) struct PinnedVerifier { standard: Arc<WebPkiServerVerifier>, pin: VerifiedPin }
impl PinnedVerifier {
    pub fn new(standard: Arc<WebPkiServerVerifier>, pin: VerifiedPin) -> Self { Self { standard, pin } }
}
impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(&self, leaf: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], name: &ServerName<'_>,
        ocsp: &[u8], now: UnixTime) -> std::result::Result<ServerCertVerified, Error> {
        let verified = self.standard.verify_server_cert(leaf, intermediates, name, ocsp, now)?;
        if ParsedCertificate::try_from(leaf)?.subject_public_key_info().as_ref() != self.pin.0 {
            return Err(Error::General("fixture endorsed SPKI mismatch".into()));
        }
        Ok(verified)
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct)
        -> std::result::Result<HandshakeSignatureValid, Error> { self.standard.verify_tls12_signature(message, cert, dss) }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct)
        -> std::result::Result<HandshakeSignatureValid, Error> { self.standard.verify_tls13_signature(message, cert, dss) }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.standard.supported_verify_schemes() }
}
