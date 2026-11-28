// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The prompter's side of gcr's secret exchange, `[sx-aes-1]`: how the
//! typed password crosses the bus to gnome-keyring without being readable
//! by anyone who watches the bus. Ported from gcr's
//! `gcr/gcr-secret-exchange.c` (the protocol) and oo7's
//! `server/src/gnome/secret_exchange.rs` (MIT, the same in Rust):
//!
//! - Diffie–Hellman over the IKE 1536-bit MODP group (RFC 3526 §2),
//!   generator 2, public keys as unsigned big-endian bytes;
//! - the shared secret, zero-padded to the prime's 192 bytes, through
//!   HKDF-SHA256 with no salt and no info into a 16-byte AES key;
//! - the secret as AES-128-CBC with PKCS#7 padding and a random 16-byte IV.
//!
//! On the bus it is a GKeyFile: `[sx-aes-1]` and base64 `public`, `secret`
//! and `iv` lines. The prompter begins with its public key; the caller's
//! `PerformPrompt` brings the caller's; the answer carries the secret.

use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::prelude::*;
use num_bigint::BigUint;
use sha2::Sha256;
use zeroize::Zeroizing;

const HEADER: &str = "[sx-aes-1]";

/// RFC 3526's group 5, 1536 bits: gcr's `ietf-ike-grp-modp-1536`
/// (`egg/egg-dh.c`), generator 2.
const PRIME: [u8; 192] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xC9, 0x0F, 0xDA, 0xA2, 0x21, 0x68, 0xC2, 0x34,
    0xC4, 0xC6, 0x62, 0x8B, 0x80, 0xDC, 0x1C, 0xD1, 0x29, 0x02, 0x4E, 0x08, 0x8A, 0x67, 0xCC, 0x74,
    0x02, 0x0B, 0xBE, 0xA6, 0x3B, 0x13, 0x9B, 0x22, 0x51, 0x4A, 0x08, 0x79, 0x8E, 0x34, 0x04, 0xDD,
    0xEF, 0x95, 0x19, 0xB3, 0xCD, 0x3A, 0x43, 0x1B, 0x30, 0x2B, 0x0A, 0x6D, 0xF2, 0x5F, 0x14, 0x37,
    0x4F, 0xE1, 0x35, 0x6D, 0x6D, 0x51, 0xC2, 0x45, 0xE4, 0x85, 0xB5, 0x76, 0x62, 0x5E, 0x7E, 0xC6,
    0xF4, 0x4C, 0x42, 0xE9, 0xA6, 0x37, 0xED, 0x6B, 0x0B, 0xFF, 0x5C, 0xB6, 0xF4, 0x06, 0xB7, 0xED,
    0xEE, 0x38, 0x6B, 0xFB, 0x5A, 0x89, 0x9F, 0xA5, 0xAE, 0x9F, 0x24, 0x11, 0x7C, 0x4B, 0x1F, 0xE6,
    0x49, 0x28, 0x66, 0x51, 0xEC, 0xE4, 0x5B, 0x3D, 0xC2, 0x00, 0x7C, 0xB8, 0xA1, 0x63, 0xBF, 0x05,
    0x98, 0xDA, 0x48, 0x36, 0x1C, 0x55, 0xD3, 0x9A, 0x69, 0x16, 0x3F, 0xA8, 0xFD, 0x24, 0xCF, 0x5F,
    0x83, 0x65, 0x5D, 0x23, 0xDC, 0xA3, 0xAD, 0x96, 0x1C, 0x62, 0xF3, 0x56, 0x20, 0x85, 0x52, 0xBB,
    0x9E, 0xD5, 0x29, 0x07, 0x70, 0x96, 0x96, 0x6D, 0x67, 0x0C, 0x35, 0x4E, 0x4A, 0xBC, 0x98, 0x04,
    0xF1, 0x74, 0x6C, 0x08, 0xCA, 0x23, 0x73, 0x27, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// Bits of the private exponent: twice the group's ~128-bit strength, as
/// NIST SP 800-57 asks of a DH exponent; gcr takes the prime's whole width,
/// oo7 128 bits. The exchange lives for one prompt.
const PRIVATE_BYTES: usize = 32;

/// What went wrong with the caller's half of the exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bad {
    /// Not an `[sx-aes-1]` key file.
    Protocol,
    /// No `public` key, or one outside the group.
    Public,
}

/// One prompt's exchange: our key pair and, once the caller's public key
/// came, the AES key.
pub(crate) struct Exchange {
    private: Zeroizing<Vec<u8>>,
    public: Vec<u8>,
    key: Option<Zeroizing<[u8; 16]>>,
}

fn prime() -> BigUint {
    BigUint::from_bytes_be(&PRIME)
}

impl Exchange {
    /// A fresh key pair from the system's randomness.
    pub fn new() -> std::io::Result<Self> {
        let mut private = Zeroizing::new(vec![0u8; PRIVATE_BYTES]);
        getrandom::getrandom(&mut private).map_err(std::io::Error::other)?;
        Ok(Self::with_private(private))
    }

    fn with_private(private: Zeroizing<Vec<u8>>) -> Self {
        let mut x = BigUint::from_bytes_be(&private);
        let public = BigUint::from(2u32).modpow(&x, &prime()).to_bytes_be();
        x.zeroize_digits();
        Self { private, public, key: None }
    }

    /// The prompter's first word: its public key.
    pub fn begin(&self) -> String {
        encode(&[("public", &self.public)])
    }

    /// Takes the caller's half (its public key) and derives the AES key;
    /// a second call with the same key is a no-op, as in gcr.
    pub fn receive(&mut self, text: &str) -> Result<(), Bad> {
        let peer = field(text, "public")?.ok_or(Bad::Public)?;
        if self.key.is_some() {
            return Ok(());
        }
        let p = prime();
        let peer = BigUint::from_bytes_be(&peer);
        // 1 and p-1 make the secret guessable; gcr's peer never sends them.
        if peer <= BigUint::from(1u32) || peer >= &p - 1u32 {
            return Err(Bad::Public);
        }
        let mut x = BigUint::from_bytes_be(&self.private);
        let mut shared = peer.modpow(&x, &p);
        x.zeroize_digits();
        let raw = Zeroizing::new(shared.to_bytes_be());
        shared.zeroize_digits();
        let mut ikm = Zeroizing::new(vec![0u8; PRIME.len()]);
        ikm[PRIME.len() - raw.len()..].copy_from_slice(&raw);
        let mut key = Zeroizing::new([0u8; 16]);
        hkdf::Hkdf::<Sha256>::new(None, &ikm).expand(&[], &mut key[..]).expect("16 bytes is a valid HKDF-SHA256 length");
        self.key = Some(key);
        Ok(())
    }

    /// The answer: our public key, and `secret` encrypted when there is one
    /// and the key was derived (a cancelled prompt sends none).
    pub fn send(&self, secret: Option<&[u8]>) -> std::io::Result<String> {
        let (Some(secret), Some(key)) = (secret, &self.key) else {
            return Ok(self.begin());
        };
        let mut iv = [0u8; 16];
        getrandom::getrandom(&mut iv).map_err(std::io::Error::other)?;
        let sealed = cbc::Encryptor::<aes::Aes128>::new(key.as_ref().into(), &iv.into()).encrypt_padded_vec_mut::<Pkcs7>(secret);
        Ok(encode(&[("public", &self.public), ("secret", &sealed), ("iv", &iv)]))
    }
}

/// `BigUint` keeps its digits in a `Vec` it does not wipe: overwrite them
/// before it goes.
trait ZeroizeDigits {
    fn zeroize_digits(&mut self);
}

impl ZeroizeDigits for BigUint {
    fn zeroize_digits(&mut self) {
        // `BigUint` gives no way to its digits but copies, and wiping a copy
        // leaves the digits themselves to be freed as they are. As many zero
        // digits assigned are written into the same buffer, over them (the
        // test below watches what is freed, should num-bigint change that).
        let zeros = vec![0u32; self.bits().div_ceil(32) as usize];
        self.assign_from_slice(&zeros);
    }
}

fn encode(fields: &[(&str, &[u8])]) -> String {
    let mut out = format!("{HEADER}\n");
    for (k, v) in fields {
        out.push_str(&format!("{k}={}\n", BASE64_STANDARD.encode(v)));
    }
    out
}

/// Field `name` of an `[sx-aes-1]` key file, decoded; `None` when absent.
fn field(text: &str, name: &str) -> Result<Option<Vec<u8>>, Bad> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    if lines.next() != Some(HEADER) {
        return Err(Bad::Protocol);
    }
    for line in lines {
        if line.starts_with('[') {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == name {
                return BASE64_STANDARD.decode(v.trim()).map(Some).map_err(|_| Bad::Protocol);
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockDecryptMut;

    /// What gnome-keyring does with our answer: decrypt with its own key.
    fn open(text: &str, key: &[u8; 16]) -> Vec<u8> {
        let secret = field(text, "secret").unwrap().unwrap();
        let iv: [u8; 16] = field(text, "iv").unwrap().unwrap().try_into().unwrap();
        cbc::Decryptor::<aes::Aes128>::new(key.into(), &iv.into()).decrypt_padded_vec_mut::<Pkcs7>(&secret).unwrap()
    }

    #[test]
    fn both_sides_derive_one_key_and_the_secret_crosses() {
        let mut prompter = Exchange::new().unwrap();
        let mut caller = Exchange::new().unwrap();
        prompter.receive(&caller.begin()).unwrap();
        caller.receive(&prompter.begin()).unwrap();
        assert_eq!(prompter.key.as_deref(), caller.key.as_deref());
        let sent = prompter.send(Some("пароль".as_bytes())).unwrap();
        assert!(sent.starts_with("[sx-aes-1]\npublic="));
        assert_eq!(open(&sent, caller.key.as_ref().unwrap()), "пароль".as_bytes());
    }

    /// oo7's vector, a real gcr answer: the AES key gcr derived and the
    /// secret it sent decrypt to "password" with our cipher setup.
    #[test]
    fn a_gcr_answer_decrypts_with_our_cipher() {
        let text = concat!("[sx-aes-1]\npublic=/V6FpknNXlOGJwPqXtN0RaED2bS5JyYbftv7WbD0gWiVTMoNgxkAuOX2g+zUO/4TdfBJ6viPRcNdYV+KcxskGvhYouFXs+IgKqNO0MF0CNnWra1I6G56SM4Bgstkx9M5J+1f83l/BTAxlLsAppeLkqEEVSQoy9jXhPOrl5XlIzF2DvriYh+FInB7SFz4VzE3KVq40p7tA9+iAVQg1o9qkQHLazFb1DfbWRgvhDVhwNkk1fIlepIeM426gdmHIAxP\nsecret=DBeLBvEgGuG", "ygDm+XnkxyQ==\niv=8e3N+gx553PgQlfTKRK3JA==\n");
        let key = [204, 53, 139, 40, 55, 167, 183, 240, 191, 252, 186, 174, 28, 36, 229, 26];
        assert_eq!(open(text, &key), b"password");
    }

    #[test]
    fn a_short_shared_secret_is_padded_to_the_prime() {
        // Exponent 1: the shared secret is the peer's key itself, 2 here —
        // one byte, which must enter HKDF as 191 zeros and a 2.
        let mut ours = Exchange::with_private(Zeroizing::new(vec![1]));
        ours.receive(&encode(&[("public", &[2])])).unwrap();
        let mut ikm = [0u8; 192];
        ikm[191] = 2;
        let mut want = [0u8; 16];
        hkdf::Hkdf::<Sha256>::new(None, &ikm).expand(&[], &mut want).unwrap();
        assert_eq!(*ours.key.unwrap(), want);
    }

    #[test]
    fn a_cancel_sends_no_secret_and_bad_halves_are_refused() {
        let mut ours = Exchange::new().unwrap();
        assert_eq!(field(&ours.send(None).unwrap(), "secret"), Ok(None));
        assert_eq!(ours.receive("[other]\npublic=AA==\n"), Err(Bad::Protocol));
        assert_eq!(ours.receive("[sx-aes-1]\n"), Err(Bad::Public));
        assert_eq!(ours.receive("[sx-aes-1]\npublic=AQ==\n"), Err(Bad::Public), "1 is outside the group");
        // Without a derived key there is nothing to encrypt with.
        assert_eq!(field(&ours.send(Some(b"x")).unwrap(), "secret"), Ok(None));
    }

    #[test]
    fn gkeyfile_spacing_and_comments_are_read() {
        let text = "# from GKeyFile\n[sx-aes-1]\npublic = AQI=\n";
        assert_eq!(field(text, "public"), Ok(Some(vec![1, 2])));
    }
}

/// #2547: `zeroize_digits` wiped a copy of the digits and freed the digits
/// themselves as they were. A spy allocator, armed only around a call, looks
/// at every block freed meanwhile for the digit's bytes.
#[cfg(test)]
mod freed {
    use super::*;
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        sync::atomic::{AtomicBool, Ordering::SeqCst},
    };

    /// A digit no other test has in memory.
    const MARK: u64 = 0x5eed_1234_abcd_9876;
    static ARMED: AtomicBool = AtomicBool::new(false);
    static SEEN: AtomicBool = AtomicBool::new(false);

    struct Spy;

    // SAFETY: forwards to the system allocator; a block is read only before it is freed.
    unsafe impl GlobalAlloc for Spy {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            System.alloc(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if ARMED.load(SeqCst) {
                let bytes = std::slice::from_raw_parts(ptr, layout.size());
                if bytes.windows(8).any(|w| w == MARK.to_ne_bytes()) {
                    SEEN.store(true, SeqCst);
                }
            }
            System.dealloc(ptr, layout)
        }
    }

    #[global_allocator]
    static SPY: Spy = Spy;

    fn freed_with_mark(f: impl FnOnce()) -> bool {
        SEEN.store(false, SeqCst);
        ARMED.store(true, SeqCst);
        f();
        ARMED.store(false, SeqCst);
        SEEN.load(SeqCst)
    }

    /// Four 64-bit digits, as a 32-byte private key has: kept on the heap.
    fn marked() -> BigUint {
        let (lo, hi) = ((MARK & 0xffff_ffff) as u32, (MARK >> 32) as u32);
        BigUint::from_slice(&[lo, hi, lo, hi, lo, hi, lo, hi])
    }

    #[test]
    fn zeroize_digits_wipes_the_digits_it_frees() {
        // The spy works: a BigUint dropped as it is frees its digits unwiped.
        let plain = marked();
        assert_eq!(plain.to_u64_digits(), [MARK; 4]);
        assert!(freed_with_mark(|| drop(std::hint::black_box(plain))), "the spy must see an unwiped digit");
        let mut x = marked();
        let leaked = freed_with_mark(|| {
            x.zeroize_digits();
            drop(std::hint::black_box(std::mem::take(&mut x)));
        });
        assert!(!leaked, "zeroize_digits left the secret digits in a buffer that was freed");
        assert_eq!(x, BigUint::default());
    }
}
