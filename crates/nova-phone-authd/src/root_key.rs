// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's identity key on disk, the production [`RootKey`]: an Ed25519 seed in the authority's private
//! directory (0600 in a 0700 directory of its owner — root in the installation), made once at init from the kernel's
//! randomness. It signs a `Receipt` or a `Declaration` and nothing else; the seed is never printed or logged.
use crate::{fresh::fill, ports::RootKey};
use nova_phone::trust::{key_id, preimage, Body, Result, Role, Signed};
use nova_private_dir::PrivateDir;
use ring::signature::{Ed25519KeyPair, KeyPair};

/// The seed's file in the authority's directory.
pub const KEY_FILE: &str = "root.key";
const SEED: usize = 32;

pub struct FileKey {
    pair: Ed25519KeyPair,
    public: [u8; 32],
}

/// Only the public half: a key printed in a log or a panic shows nothing secret.
impl std::fmt::Debug for FileKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FileKey {{ public: ")?;
        for byte in &self.public { write!(f, "{byte:02x}")?; }
        write!(f, " }}")
    }
}

/// Overwrites a seed buffer in a way the optimizer keeps.
fn wipe(seed: &mut [u8]) {
    for byte in seed.iter_mut() {
        // SAFETY: a valid, aligned, exclusive reference to one byte.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

impl FileKey {
    /// A new identity: a seed from the kernel, stored durably before the key is used. Fails if one exists.
    pub fn create(dir: &mut PrivateDir) -> Result<Self> {
        let mut seed = [0; SEED];
        let made = fill(&mut seed).and_then(|()| dir.create(KEY_FILE, &seed).map_err(|_| "cannot store the root key")).and_then(|()| Self::from_seed(&seed));
        wipe(&mut seed);
        made
    }

    /// The identity stored at init. A missing, foreign, wider than 0600 or malformed file is refused.
    pub fn load(dir: &PrivateDir) -> Result<Self> {
        let mut seed = dir.read(KEY_FILE, SEED as u64).map_err(|_| "cannot read the root key")?.ok_or("no root key")?;
        let key = if seed.len() == SEED { Self::from_seed(&seed) } else { Err("root key malformed") };
        wipe(&mut seed);
        key
    }

    fn from_seed(seed: &[u8]) -> Result<Self> {
        let pair = Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| "root key malformed")?;
        let public = pair.public_key().as_ref().try_into().map_err(|_| "root key malformed")?;
        Ok(Self { pair, public })
    }
}

impl RootKey for FileKey {
    fn public(&self) -> [u8; 32] { self.public }

    fn sign(&self, body: Body) -> Result<Signed> {
        // Plan D-B: the root signs registrations and declarations, never a per-request frame.
        if !matches!(body, Body::Receipt(_) | Body::Declaration(_)) { return Err("the root key signs receipts and declarations only"); }
        let key = key_id(Role::Root, &self.public);
        let signature = self.pair.sign(&preimage(&body, key)?).as_ref().to_vec();
        Ok(Signed { key, body, signature })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use nova_phone::trust::{verify, Declaration, PublicKey};
    use std::os::unix::fs::PermissionsExt;

    fn declaration(key: &FileKey) -> Body {
        Body::Declaration(Declaration { computer: key_id(Role::Root, &key.public()), generation: 1, application: 1, transport: [2; 32], response: [3; 32] })
    }

    #[test]
    fn the_key_is_made_once_kept_private_and_signs_only_its_two_documents() {
        let scratch = Scratch::new();
        let path = scratch.path("phone");
        let mut dir = PrivateDir::open(&path, true).unwrap();
        let key = FileKey::create(&mut dir).unwrap();
        assert!(FileKey::create(&mut dir).is_err(), "an identity is never replaced by init");
        assert_eq!(std::fs::metadata(path.join(KEY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        let signed = key.sign(declaration(&key)).unwrap();
        verify(&signed, &PublicKey { role: Role::Root, public: key.public().to_vec() }).unwrap();
        assert_eq!(key.sign(Body::PairConfirm { receipt: [1; 32] }).unwrap_err(), "the root key signs receipts and declarations only");
        assert_eq!(key.sign(Body::RequestKey { receipt: [1; 32] }).unwrap_err(), "the root key signs receipts and declarations only");
        // The same identity after a restart; Debug shows the public key only.
        drop(dir);
        let dir = PrivateDir::open(&path, false).unwrap();
        let again = FileKey::load(&dir).unwrap();
        assert_eq!(again.public(), key.public());
        let seed = std::fs::read(path.join(KEY_FILE)).unwrap();
        let shown = format!("{again:?}");
        let seed_hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
        assert!(!shown.contains(&seed_hex) && shown.contains("public"));
        // A file others may read is not a key.
        std::fs::set_permissions(path.join(KEY_FILE), std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(FileKey::load(&dir).is_err());
    }
}
