// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Certificates from publicly disclosed Ed25519 seeds. No identity key generation.
use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, PKCS_ED25519, date_time_ymd};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use ring::signature::{self, KeyPair as _};
use super::NAME;

// Public RFC8032 TEST 1 owner root, TEST 2 transport, TEST 3 fixture certificate issuer.
pub(crate) const ROOT_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
pub(crate) const ROOT_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const TRANSPORT_SEED: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
const ISSUER_SEED: &str = "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7";
const OTHER_SEED: &str = "4242424242424242424242424242424242424242424242424242424242424242";

pub(crate) fn unhex(value: &str) -> Vec<u8> {
    assert!(value.len().is_multiple_of(2));
    value.as_bytes().as_chunks::<2>().0.iter().map(|s| u8::from_str_radix(std::str::from_utf8(s).unwrap(), 16).unwrap()).collect()
}
pub(crate) fn root() -> signature::Ed25519KeyPair {
    let key = signature::Ed25519KeyPair::from_seed_unchecked(&unhex(ROOT_SEED)).unwrap();
    assert_eq!(key.public_key().as_ref(), unhex(ROOT_PUBLIC)); key
}
fn pkcs8(seed: &str) -> Vec<u8> { [unhex("302e020100300506032b657004220420"), unhex(seed)].concat() }
fn key(seed: &str) -> KeyPair {
    KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(pkcs8(seed)), &PKCS_ED25519).unwrap()
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind { Valid, Renewed, OtherSpki, WrongName, Expired, Future, ClientEku, OtherCa }
pub(crate) struct Certificates {
    pub ca: CertificateDer<'static>,
    pub leaf: CertificateDer<'static>,
    pub private: PrivateKeyDer<'static>,
    pub spki: Vec<u8>,
}
impl Certificates {
    pub fn make(kind: Kind) -> Self {
        let mut ca = CertificateParams::new(vec![]).unwrap();
        ca.not_before = date_time_ymd(2020, 1, 1); ca.not_after = date_time_ymd(2040, 1, 1);
        ca.serial_number = Some(1u64.into()); ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let issuer = key(ISSUER_SEED); let ca_cert = ca.clone().self_signed(&issuer).unwrap();
        let leaf_seed = if matches!(kind, Kind::OtherSpki) { OTHER_SEED } else { TRANSPORT_SEED };
        let transport = key(leaf_seed);
        let name = if matches!(kind, Kind::WrongName) { "other.fixture.invalid" } else { NAME };
        let mut leaf = CertificateParams::new(vec![name.into()]).unwrap(); leaf.serial_number = Some(if matches!(kind, Kind::Renewed) { 3u64.into() } else { 2u64.into() });
        leaf.not_before = date_time_ymd(if matches!(kind, Kind::Future) { 2030 } else { 2020 }, 1, 1);
        leaf.not_after = date_time_ymd(if matches!(kind, Kind::Expired) { 2021 } else { 2040 }, 1, 1);
        leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        leaf.extended_key_usages = vec![if matches!(kind, Kind::ClientEku) {
            ExtendedKeyUsagePurpose::ClientAuth
        } else { ExtendedKeyUsagePurpose::ServerAuth }];
        let leaf = if matches!(kind, Kind::OtherCa) {
            let other = key(OTHER_SEED); let other_ca = ca.self_signed(&other).unwrap();
            leaf.signed_by(&transport, &other_ca, &other).unwrap()
        } else { leaf.signed_by(&transport, &ca_cert, &issuer).unwrap() };
        Self { ca: ca_cert.der().clone(), leaf: leaf.der().clone(),
            private: PrivatePkcs8KeyDer::from(pkcs8(leaf_seed)).into(), spki: transport.public_key_der() }
    }
}
