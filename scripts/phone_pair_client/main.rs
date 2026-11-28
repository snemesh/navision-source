// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's side of the composed pairing check (scripts/check-phone-pair-client): the client core of the iOS app
//! (`nova-phone-core`, built from the exact revision of a TestFlight build by `git archive`) driven the way its Swift
//! adapters drive it — `parse_pairing_code`, `PairingAttempt::begin` and `run` on the code's endpoints in order,
//! `ComputerClient::paired` from the finished record, then `confirm_pairing` (one verified Overview) every 3 s until
//! the record's `until` (`ComputerLink.swift`), then the project list. The only stand-ins are the ports the phone
//! keeps outside the core: software P-256 keys for the Secure Enclave, memory for the used-offer marks, the system
//! RNG. Test tooling only: never built into the app.
//!
//! `phone-pair-client CODE` prints one line per step (`comparing`, `paired`, `confirmed after N`, `projects`) and
//! exits 0 only when the computer confirmed the pairing with a verified Overview.
use nova_phone_core::pairing::*;
use nova_phone_core::{ComputerClient, ComputerPairing, PairingConfirmation, RequestSigner};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use std::{collections::HashSet, process::ExitCode, sync::{Arc, Mutex}, time::{Duration, SystemTime, UNIX_EPOCH}};

/// The pause between two `confirm_pairing` calls, as `ComputerLink.swift` waits (`Task.sleep(for: .seconds(3))`).
const AGAIN: Duration = Duration::from_secs(3);

fn p256() -> EcdsaKeyPair {
    let rng = SystemRandom::new();
    let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).expect("key");
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, document.as_ref(), &rng).expect("key")
}

/// The Secure Enclave's three keys, in software.
struct Keys { link: EcdsaKeyPair, request: EcdsaKeyPair, decision: EcdsaKeyPair }
impl Keys {
    fn of(&self, role: PairingKeyRole) -> &EcdsaKeyPair {
        match role { PairingKeyRole::Link => &self.link, PairingKeyRole::Request => &self.request, PairingKeyRole::Decision => &self.decision }
    }
    fn raw(key: &EcdsaKeyPair, bytes: &[u8]) -> Result<Vec<u8>, PairingPortError> {
        key.sign(&SystemRandom::new(), bytes).map(|s| s.as_ref().to_vec()).map_err(|_| PairingPortError::Failed)
    }
}
impl PairingSigner for Keys {
    fn public_keys(&self) -> Result<PairingKeys, PairingPortError> {
        let point = |key: &EcdsaKeyPair| key.public_key().as_ref().to_vec();
        Ok(PairingKeys { link: point(&self.link), request: point(&self.request), decision: Some(point(&self.decision)) })
    }
    fn sign(&self, role: PairingKeyRole, preimage: Vec<u8>) -> Result<Vec<u8>, PairingPortError> { Self::raw(self.of(role), &preimage) }
}
struct Request(Arc<Keys>);
impl RequestSigner for Request {
    fn sign(&self, preimage: Vec<u8>) -> Result<Vec<u8>, PairingPortError> { Keys::raw(&self.0.request, &preimage) }
}

#[derive(Default)]
struct Marks(Mutex<HashSet<Vec<u8>>>);
impl PairingUsedOffers for Marks {
    fn burn(&self, offer: Vec<u8>) -> Result<(), PairingPortError> {
        if self.0.lock().map_err(|_| PairingPortError::Store)?.insert(offer) { Ok(()) } else { Err(PairingPortError::Used) }
    }
}
struct Fresh;
impl PairingFresh for Fresh {
    fn fresh(&self) -> Result<Vec<u8>, PairingPortError> {
        let mut bytes = vec![0; 32];
        SystemRandom::new().fill(&mut bytes).map_err(|_| PairingPortError::NoFreshBytes)?;
        Ok(bytes)
    }
}
struct Display;
impl PairingDisplay for Display {
    fn comparing(&self, code: String) { println!("comparing {code}"); }
    fn confirming(&self) { println!("confirming"); }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn main() -> ExitCode {
    let Some(text) = std::env::args().nth(1) else { eprintln!("usage: phone-pair-client CODE"); return ExitCode::from(2) };
    let code = match parse_pairing_code(text) { Ok(c) => c, Err(e) => { println!("failed parse {e:?}"); return ExitCode::FAILURE } };
    let keys = Arc::new(Keys { link: p256(), request: p256(), decision: p256() });
    let attempt = match PairingAttempt::begin(code.offer.clone(), "iPhone".into(), vec![], Arc::new(Marks::default()), keys.clone(), Arc::new(Fresh)) {
        Ok(a) => a,
        Err(e) => { println!("failed begin {e:?}"); return ExitCode::FAILURE }
    };
    // An ended connection is not a verdict: the same attempt goes on at the next address (CorePairing.swift).
    let mut finished = None;
    for endpoint in &code.endpoints {
        match attempt.run(endpoint.clone(), Arc::new(Display)) {
            Ok(f) => { finished = Some((f, endpoint.clone())); break }
            Err(PairingError::ComputerEnded) => println!("ended {endpoint}"),
            Err(e) => { println!("failed run {e:?}"); return ExitCode::FAILURE }
        }
    }
    let Some((f, endpoint)) = finished else { println!("failed run ComputerEnded"); return ExitCode::FAILURE };
    println!("paired grant={} projects={} say={} decides={}", f.grant, f.projects.join(","), f.say, f.decides);
    let pairing = ComputerPairing { root: f.root, signed_declaration: f.signed_declaration, computer: f.computer, device: f.device,
        epoch: f.epoch, grant: f.grant, request_public: keys.request.public_key().as_ref().to_vec(),
        decision_public: f.decides.then(|| keys.decision.public_key().as_ref().to_vec()), endpoints: vec![endpoint] };
    let client = match ComputerClient::paired(pairing, Arc::new(Request(keys.clone())), None) {
        Ok(c) => c,
        Err(e) => { println!("failed paired {e:?}"); return ExitCode::FAILURE }
    };
    let mut attempts = 0;
    loop {
        attempts += 1;
        if client.confirm_pairing() == PairingConfirmation::Confirmed { break }
        if now() > f.until { println!("failed confirm after {attempts}"); return ExitCode::FAILURE }
        std::thread::sleep(AGAIN);
    }
    println!("confirmed after {attempts}");
    match client.projects() {
        Ok(projects) => println!("projects {}", projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(",")),
        Err(e) => { println!("failed projects {e:?}"); return ExitCode::FAILURE }
    }
    ExitCode::SUCCESS
}
