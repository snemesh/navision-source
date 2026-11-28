// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual crypto with PUBLIC test keys only. Never an application signer/key factory.
use super::{Id, Result, hash, unhex};
use super::codec::{self, Frame, Phase};
use ring::{rand::SystemRandom, signature::{self, KeyPair}};

// RFC 8032 section 7.1 TEST 1. PUBLICLY DISCLOSED fixture seed, no live identity.
const ED_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
const ED_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
// P-256 generator G with PUBLIC private scalar = 1. Test only, never generated.
const P256_PUBLIC: &str = concat!("046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
    "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5");
const ORDER: &str = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";

pub(crate) fn owner_public() -> Vec<u8> { unhex(ED_PUBLIC) }
pub(crate) fn device_public() -> Vec<u8> { unhex(P256_PUBLIC) }

pub(crate) fn owner_identity_for(public: &[u8]) -> Id {
    hash(&[b"nova-b2-research-R0-owner-ed25519\0".as_slice(), public].concat())
}
pub(crate) fn owner_identity() -> Id { owner_identity_for(&owner_public()) }

fn order() -> [u8; 32] { unhex(ORDER).try_into().unwrap() }

fn half_order() -> [u8; 32] {
    let n = order(); let mut half = [0; 32]; let mut carry = 0;
    for (i, byte) in n.iter().enumerate() { half[i] = (byte >> 1) | carry; carry = (byte & 1) << 7; }
    half
}

pub(crate) fn reflected_s(signature: &[u8]) -> Vec<u8> {
    assert_eq!(signature.len(), 64);
    let mut result = signature.to_vec();
    let n = order(); let mut borrow: i16 = 0;
    for i in (0..32).rev() {
        let byte = i16::from(n[i]) - i16::from(signature[32 + i]) - borrow;
        result[32 + i] = byte.rem_euclid(256) as u8;
        borrow = i16::from(byte < 0);
    }
    result
}

pub(crate) fn low_s(signature: &[u8]) -> Result<Vec<u8>> {
    if signature.len() != 64 { return Err("signature must be raw r||s"); }
    let s: [u8; 32] = signature[32..].try_into().unwrap();
    Ok(if s > half_order() { reflected_s(signature) } else { signature.to_vec() })
}

fn strict_p256(public: &[u8], signature: &[u8]) -> Result<()> {
    if public.len() != 65 || public[0] != 4 || signature.len() != 64 { return Err("wrong key/signature encoding"); }
    let r: [u8; 32] = signature[..32].try_into().unwrap();
    let s: [u8; 32] = signature[32..].try_into().unwrap();
    if r == [0; 32] || r >= order() || s == [0; 32] || s > half_order() { return Err("out-of-range/non-low-S scalar"); }
    Ok(())
}

/// Raw signing exists ONLY to make malformed-but-correctly-signed negative fixtures.
pub(crate) fn sign_raw_fixture(algorithm: u8, bytes: &[u8]) -> Vec<u8> {
    match algorithm {
        1 => signature::Ed25519KeyPair::from_seed_unchecked(&unhex(ED_SEED)).unwrap().sign(bytes).as_ref().to_vec(),
        2 => {
            let mut scalar = [0; 32]; scalar[31] = 1; // Public fixture, not a secret.
            let rng = SystemRandom::new(); // Random ECDSA nonce ONLY; no key generation.
            let pair = signature::EcdsaKeyPair::from_private_key_and_public_key(
                &signature::ECDSA_P256_SHA256_FIXED_SIGNING, &scalar, &device_public(), &rng).unwrap();
            low_s(pair.sign(&rng, bytes).unwrap().as_ref()).unwrap()
        }
        _ => panic!("no research algorithm agility"),
    }
}

pub(crate) fn sign(frame: &Frame) -> Result<Vec<u8>> { Ok(sign_raw_fixture(frame.algorithm, &frame.encode()?)) }

pub(crate) fn verify(bytes: &[u8], public: &[u8], sig: &[u8], expected: Phase) -> Result<Frame> {
    let frame = codec::decode(bytes)?;
    if frame.phase != expected { return Err("wrong signature purpose"); }
    let algorithm = if frame.algorithm == 1 {
        if public.len() != 32 || sig.len() != 64 || frame.binding.computer != owner_identity_for(public) {
            return Err("wrong owner key/identity");
        }
        &signature::ED25519 as &dyn signature::VerificationAlgorithm
    } else {
        strict_p256(public, sig)?;
        &signature::ECDSA_P256_SHA256_FIXED as &dyn signature::VerificationAlgorithm
    };
    signature::UnparsedPublicKey::new(algorithm, public).verify(bytes, sig).map_err(|_| "bad signature")?;
    Ok(frame)
}

#[test]
fn rfc8032_known_answer_and_p256_fixed_public_fixture() {
    let pair = signature::Ed25519KeyPair::from_seed_unchecked(&unhex(ED_SEED)).unwrap();
    assert_eq!(pair.public_key().as_ref(), owner_public());
    let expected = unhex(concat!("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
        "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"));
    assert_eq!(pair.sign(b"").as_ref(), expected);
    signature::UnparsedPublicKey::new(&signature::ED25519, owner_public()).verify(b"", &expected).unwrap();
    let signed = sign_raw_fixture(2, b"known public P-256 scalar one fixture");
    strict_p256(&device_public(), &signed).unwrap();
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, device_public())
        .verify(b"known public P-256 scalar one fixture", &signed).unwrap();
}
