// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signature primitives shared by the signed codecs: SHA-256, the two pinned algorithms, P-256 low-S, raw verification.
use crate::wire::{Result, Wire, R, W};
use ring::{digest as hashes, signature};

pub type Id = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm { Ed25519, P256 }

impl Wire for Algorithm {
    fn put(&self, w: &mut W) -> Result<()> { match self { Self::Ed25519 => 1u8, Self::P256 => 2u8 }.put(w) }
    fn get(r: &mut R<'_>) -> Result<Self> { match u8::get(r)? { 1 => Ok(Self::Ed25519), 2 => Ok(Self::P256), _ => Err("unknown enum") } }
}

/// The order of the P-256 group.
const ORDER: [u8; 32] = [
    255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255,
    188, 230, 250, 173, 167, 23, 158, 132, 243, 185, 202, 194, 252, 99, 37, 81,
];

fn half() -> Id {
    let mut x = ORDER;
    let mut carry = 0;
    for b in &mut x {
        let c = *b & 1;
        *b = (*b >> 1) | carry;
        carry = c << 7;
    }
    x
}

pub fn digest(bytes: &[u8]) -> Id { hashes::digest(&hashes::SHA256, bytes).as_ref().try_into().unwrap() }

/// A raw r‖s P-256 signature with `s` in the lower half of the order (`n − s` otherwise).
pub fn normalize_p256(sig: &[u8]) -> Result<Vec<u8>> {
    if sig.len() != 64 { return Err("raw signature required"); }
    let mut out = sig.to_vec();
    if sig[32..] > half()[..] {
        let mut borrow = 0i16;
        for i in (0..32).rev() {
            let v = i16::from(ORDER[i]) - i16::from(sig[32 + i]) - borrow;
            out[32 + i] = v.rem_euclid(256) as u8;
            borrow = i16::from(v < 0);
        }
    }
    Ok(out)
}

/// Verifies a raw 64-byte signature of `message()` under `public`: Ed25519 (32-byte key) or P-256/SHA-256
/// (uncompressed SEC1 point, non-zero in-range `r`, low `s`). The message is built only after the widths pass.
pub(crate) fn verify_raw(algorithm: Algorithm, public: &[u8], sig: &[u8], message: impl FnOnce() -> Result<Vec<u8>>) -> Result<()> {
    if sig.len() != 64 { return Err("signature width"); }
    let scheme: &dyn signature::VerificationAlgorithm = match algorithm {
        Algorithm::Ed25519 => {
            if public.len() != 32 { return Err("owner key width"); }
            &signature::ED25519
        }
        Algorithm::P256 => {
            if public.len() != 65 || public[0] != 4 { return Err("SEC1 uncompressed required"); }
            let r: Id = sig[..32].try_into().unwrap();
            let s: Id = sig[32..].try_into().unwrap();
            if r == [0; 32] || r >= ORDER || s == [0; 32] || s > half() { return Err("P256 scalar/highS"); }
            &signature::ECDSA_P256_SHA256_FIXED
        }
    };
    signature::UnparsedPublicKey::new(scheme, public).verify(&message()?, sig).map_err(|_| "signature")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_s_is_kept_and_high_s_is_mirrored() {
        let mut sig = [0u8; 64];
        sig[63] = 1;
        assert_eq!(normalize_p256(&sig).unwrap(), sig);
        let mut high = [0u8; 64];
        high[32..].copy_from_slice(&ORDER);
        high[63] -= 1; // n − 1 mirrors to 1
        assert_eq!(normalize_p256(&high).unwrap(), sig);
        assert!(normalize_p256(&sig[..63]).is_err());
    }

    #[test]
    fn widths_are_refused_before_the_message_is_built() {
        let never = || -> Result<Vec<u8>> { panic!("built") };
        assert_eq!(verify_raw(Algorithm::Ed25519, &[0; 32], &[0; 63], never), Err("signature width"));
        assert_eq!(verify_raw(Algorithm::Ed25519, &[0; 31], &[0; 64], never), Err("owner key width"));
        assert_eq!(verify_raw(Algorithm::P256, &[4; 64], &[0; 64], never), Err("SEC1 uncompressed required"));
        let mut high = [1u8; 64];
        high[32..].copy_from_slice(&ORDER);
        assert_eq!(verify_raw(Algorithm::P256, &[4; 65], &high, never), Err("P256 scalar/highS"));
    }
}
