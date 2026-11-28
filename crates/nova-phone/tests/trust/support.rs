// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Published test keys and one complete pairing built from the public API.
use nova_phone::trust::*;
use ring::{rand::SystemRandom, signature::{self, KeyPair}};

pub fn unhex(s: &str) -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() }
pub fn hex(s: &[u8]) -> String { s.iter().map(|b| format!("{b:02x}")).collect() }
pub fn id(byte: u8) -> Id { [byte; 32] }

/// RFC 8032 test 1 seed: a PUBLIC key, never an identity.
fn root_pair() -> signature::Ed25519KeyPair {
    signature::Ed25519KeyPair::from_seed_unchecked(&unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")).unwrap()
}
pub fn root() -> [u8; 32] { root_pair().public_key().as_ref().try_into().unwrap() }

/// PUBLIC P-256 scalars 1, 2, 3 (k·G from the curve's published test points).
const POINTS: [&str; 3] = [
    "046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c2964fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
    "047cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc4766997807775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1",
    "045ecbe4d1a6330a44c8f7ef951d4bf165e6c6b721efada985fb41661bc6e7fd6c8734640c4998ff7e374b06ce1a64a2ecd82ab036384fb83d9a79b127a27d5032",
];
pub fn device_key(role: Role) -> PublicKey {
    let scalar = match role { Role::Link => 1, Role::Device => 2, Role::Decision => 3, _ => panic!("not a device role") };
    PublicKey { role, public: unhex(POINTS[scalar - 1]) }
}

pub fn raw_sign(role: Role, bytes: &[u8]) -> Vec<u8> {
    if role == Role::Root { return root_pair().sign(bytes).as_ref().to_vec(); }
    let key = device_key(role);
    let mut scalar = [0; 32];
    scalar[31] = match role { Role::Link => 1, Role::Device => 2, _ => 3 };
    let rng = SystemRandom::new();
    let pair = signature::EcdsaKeyPair::from_private_key_and_public_key(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &scalar, &key.public, &rng).unwrap();
    normalize_p256(pair.sign(&rng, bytes).unwrap().as_ref()).unwrap()
}

/// Signs `body` with the test key of the role its purpose belongs to.
pub fn sign(body: Body) -> Signed {
    let role = body.role();
    let key = if role == Role::Root { key_id(Role::Root, &root()) } else { device_key(role).id() };
    let signature = raw_sign(role, &preimage(&body, key).unwrap());
    Signed { key, body, signature }
}

pub fn declaration(generation: u64) -> Signed {
    sign(Body::Declaration(Declaration { computer: key_id(Role::Root, &root()), generation, application: 1, transport: id(20), response: [21; 32] }))
}

/// Everything one honest pairing produces, in order.
pub struct Pairing {
    pub offer: Offer,
    pub signed_intent: Vec<u8>,
    pub commit: Commit,
    pub nonce: Nonce,
    pub opened: Opened,
    pub receipt: Vec<u8>,
    pub receipt_digest: Id,
}

pub fn intent(offer: &Offer, decision: bool) -> PairIntent {
    PairIntent {
        offer: offer.digest().unwrap(),
        declaration: offer.declaration,
        name: "iPhone Тест".into(),
        link: device_key(Role::Link).public,
        request: device_key(Role::Device).public,
        decision: decision.then(|| device_key(Role::Decision).public),
        nonce: id(31),
    }
}

pub fn receipt_for(offer: &Offer, opened: &Opened, decide: bool) -> Receipt {
    Receipt {
        computer: key_id(Role::Root, &offer.root),
        device: id(40),
        epoch: id(41),
        declaration: offer.declaration,
        transcript: opened.transcript,
        link: opened.link.id(),
        request: opened.request.id(),
        decision: opened.decision.as_ref().map(PublicKey::id),
        grants: Grants { revision: 1, projects: vec!["alpha".into(), "beta".into()], say: true, decide },
        issued: 1_800_000_000,
    }
}

pub fn offer() -> Offer {
    Offer { root: root(), declaration: declaration(1).digest().unwrap(), offer: id(30), expires: 2_000_000_000 }
}

pub fn pairing(decision: bool) -> Pairing {
    pairing_with(encode(&sign(Body::PairIntent(intent(&offer(), decision)))).unwrap())
}

/// The pairing around one given signed intent. P-256 signatures are randomized, so retained vectors rebuild
/// the rest of the run from the retained intent, not from a fresh one.
pub fn pairing_with(signed_intent: Vec<u8>) -> Pairing {
    let offer = offer();
    let commit = Commit { offer: offer.digest().unwrap(), commitment: commitment(&signed_intent) };
    let nonce = Nonce { commitment: commit.commitment, nonce: id(32) };
    let opened = open_intent(&offer, &commit, &nonce, &signed_intent, 1_800_000_000).unwrap();
    let decide = opened.decision.is_some();
    let signed = sign(Body::Receipt(receipt_for(&offer, &opened, decide)));
    Pairing { receipt_digest: signed.digest().unwrap(), receipt: encode(&signed).unwrap(), offer, signed_intent, commit, nonce, opened }
}
