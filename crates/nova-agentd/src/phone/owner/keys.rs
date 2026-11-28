// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's two working keys (plan D-B), kept in `<state>/phone-owner/<uid>/keys` — a private directory of this
//! user (0700, files 0600, reached without symlinks, `nova-private-dir`) beside the delivery ledger, outside `~/.local`:
//! the TLS transport key (ECDSA P-256, PKCS#8 — Apple's TLS stack verifies P-256 server certificates) and the response
//! key (`Role::Owner`, Ed25519 seed). Made once from the kernel's randomness, never logged; their public halves go
//! to the root authority for the declaration. A captured owner process can misuse them until rotation (D-D).
use super::ports::Respond;
use nova_phone::app::{preimage, Document, Id, PublicKey, Role, Signed};
use nova_private_dir::PrivateDir;
use ring::{rand::{SecureRandom, SystemRandom}, signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING}};
use std::{io, path::{Path, PathBuf}};

const TRANSPORT: &str = "transport.p256.pk8";
const RESPONSE: &str = "response.ed25519.seed";
/// Largest key file: a P-256 PKCS#8 document is ~138 bytes.
const MAX_KEY: u64 = 4096;

fn bad(what: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, what.to_string()) }

/// `<root>/phone-owner/<uid>/keys`.
pub(crate) fn path(root: &Path, uid: u32) -> PathBuf { root.join("phone-owner").join(uid.to_string()).join("keys") }

/// The response key as the `Respond` port.
pub(crate) struct Response(Ed25519KeyPair);

impl Response {
    pub fn public(&self) -> PublicKey { PublicKey { role: Role::Owner, public: self.0.public_key().as_ref().to_vec() } }
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Response({:02x?})", &self.0.public_key().as_ref()[..4]) }
}

impl Respond for Response {
    fn sign(&self, document: Document) -> Result<Signed, &'static str> {
        let key = self.public();
        let algorithm = Role::Owner.algorithm();
        let bytes = preimage(&document, algorithm, key.id())?;
        Ok(Signed { algorithm, key: key.id(), document, signature: self.0.sign(&bytes).as_ref().to_vec() })
    }
}

/// Both keys, loaded or made.
pub(crate) struct Keys { pub transport: Vec<u8>, pub response: Response }

impl Keys {
    /// Opens the directory (made 0700 if missing, under ancestors the installation made) and loads both keys, making
    /// whichever is missing. A malformed key is a refusal, never silently replaced: replacing it would need a new
    /// declaration, which only the person allows.
    pub fn open(path: &Path) -> io::Result<Self> {
        let init = !path.exists();
        let mut dir = PrivateDir::open(path, init)?;
        let rng = SystemRandom::new();
        let transport = match dir.read(TRANSPORT, MAX_KEY)? {
            Some(bytes) => bytes,
            None => {
                let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).map_err(|_| bad("no randomness"))?;
                dir.create(TRANSPORT, made.as_ref())?;
                made.as_ref().to_vec()
            }
        };
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &transport, &rng).map_err(|_| bad("transport key malformed"))?;
        let seed = match dir.read(RESPONSE, MAX_KEY)? {
            Some(seed) => seed,
            None => {
                let mut seed = vec![0; 32];
                rng.fill(&mut seed).map_err(|_| bad("no randomness"))?;
                dir.create(RESPONSE, &seed)?;
                seed
            }
        };
        let response = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| bad("response key malformed"))?;
        Ok(Self { transport, response: Response(response) })
    }
}

/// What the declaration in force must name for this owner to serve under it: our transport SPKI digest and response
/// key. Anything else means the keys need a new declaration (the person's window).
pub(crate) fn declared(declaration: &[u8], transport: &Id, response: &PublicKey) -> bool {
    match nova_phone::trust::decode(declaration) {
        Ok(signed) => matches!(signed.body, nova_phone::trust::Body::Declaration(d)
            if d.transport == *transport && d.response.as_slice() == response.public.as_slice()),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn keys_are_made_once_kept_private_and_loaded_the_same() {
        let root = crate::journal::tests::scratch();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let user = root.join("phone-owner").join(uid.to_string());
        std::fs::create_dir_all(&user).unwrap();
        std::fs::set_permissions(root.join("phone-owner"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o700)).unwrap();
        let at = path(&root, uid);
        let first = Keys::open(&at).unwrap();
        let mode = std::fs::metadata(&at).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        for f in [TRANSPORT, RESPONSE] { assert_eq!(std::fs::metadata(at.join(f)).unwrap().permissions().mode() & 0o777, 0o600, "{f}"); }
        let spki = super::super::tls::Transport::new(&first.transport).unwrap().spki;
        let public = first.response.public();
        assert!(!format!("{:?}", first.response).contains(&format!("{:02x?}", &public.public[..8])), "Debug shows no more than a prefix");
        drop(first);
        let again = Keys::open(&at).unwrap();
        assert_eq!((super::super::tls::Transport::new(&again.transport).unwrap().spki, again.response.public()), (spki, public));
        std::fs::remove_dir_all(root).unwrap();
    }
}
