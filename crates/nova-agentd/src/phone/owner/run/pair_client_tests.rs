// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pairing ceremony as a phone runs it: the kind of a connection from its first frame, and — with the
//! iOS app's own client core of a given build (`NOVA_PHONE_CLIENT`, scripts/check-phone-pair-client) — a whole
//! pairing through the real relay and TLS into the production owner and the real root authority, confirmed by one
//! verified Overview. The authority runs `--session --fake-allow` on a private `dbus-daemon`: the stand-in for the
//! person's polkit «yes» that it refuses anywhere but off the system bus. Nothing is weakened for the test: the
//! phone checks the root, the declaration and the TLS key; the authority opens the reveal and signs the receipt; the
//! owner admits the first Overview only after the registry feed made the registration active.
use super::{exchange::pairing, harness::{Stand, GRANTED, HANG}, End};
use crate::phone::owner::{admission::Profile, authd_stand::Authd, bus::Bus};
use nova_phone::{transport::PairingCode, trust::Commit};
use std::{process::Command, sync::Arc};

/// The contract's own vector of the phone's first pairing frame (`unsigned.commit`).
const VECTORS: &str = include_str!("../../../../../nova-phone/tests/trust/vectors.json");

/// After the first served read, how long further ends are collected: the phone's later connections end at once.
const LATER: std::time::Duration = std::time::Duration::from_secs(2);

fn unhex(text: &str) -> Vec<u8> { (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect() }

#[test]
fn the_bare_commit_opens_a_pairing_connection_and_an_application_document_does_not() {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
    let commit = unhex(vectors["unsigned"]["commit"].as_str().unwrap());
    assert_eq!(commit.len(), 64, "offer ‖ commitment, no magic");
    assert!(!commit.starts_with(nova_phone::trust::MAGIC), "the trust magic is in signed preimages only");
    assert!(pairing(&commit), "the phone's first frame of the contract is a pairing connection");
    assert!(pairing(&Commit { offer: [1; 32], commitment: [2; 32] }.encode().unwrap()));
    // An application document is never one, even when its bytes would also read as a Commit.
    let mut app = nova_phone::app::MAGIC.to_vec();
    app.resize(64, 7);
    assert!(Commit::decode(&app).is_ok() && !pairing(&app));
    // Anything else stays on the application path and is refused there by `app::decode`, as before.
    for other in [vec![], vec![1; 63], vec![1; 65], [nova_phone::trust::MAGIC, &[0; 39]].concat(), vec![0; 64]] {
        assert!(!pairing(&other), "{other:?}");
    }
}

#[test]
#[ignore = "needs nova-phoned, nova-phone-authd and the phone's client core: scripts/check-phone-pair-client"]
fn the_phone_core_of_a_build_pairs_through_the_production_owner_and_confirms_with_a_verified_overview() {
    let Ok(client) = std::env::var("NOVA_PHONE_CLIENT") else { eprintln!("skipped: NOVA_PHONE_CLIENT is not set"); return };
    let dir = crate::journal::tests::scratch();
    let Some(authd) = Authd::start(&dir) else { return };
    let bus = Arc::new(Bus::at(&authd.address).unwrap());
    let Some(s) = Stand::start_with(dir, Profile::DECISIONS, false, Some(bus.clone())) else { return };
    // The person's `nova-agentd phone-pair --project …`: a one-use offer, the code with the relay's address.
    let offer = bus.offer(&[GRANTED[0].to_string()], false, false).unwrap();
    let code = PairingCode { offer, endpoints: vec![format!("127.0.0.1:{}", s.relay.port)] }.to_text().unwrap();
    let out = Command::new(&client).arg(&code).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    eprintln!("phone:\n{said}{}", String::from_utf8_lossy(&out.stderr));
    // The owner's ends, in order: the pairing connection, then every application connection the phone made.
    // The phone exits once it read its last answer; the owner logs that connection at its clean end, a moment later.
    let mut ends = vec![];
    while let Some(end) = s.ended_within(if ends.contains(&End::Answered("read")) && ends.contains(&End::Answered("pairing")) { LATER } else { HANG }) {
        ends.push(end);
    }
    eprintln!("owner: {ends:?}");
    assert!(ends.contains(&End::Answered("pairing")), "the pairing connection reached the authority and was confirmed: {ends:?}");
    // The phone opens its first Overview as soon as it wrote its confirmations; until the registry feed has brought the
    // activation to the owner that one is refused as unregistered, and the phone asks again (every 3 s, as the app).
    assert!(ends.iter().all(|e| matches!(e, End::Answered(_) | End::Refused(super::super::admission::Refusal::Unregistered))), "{ends:?}");
    assert!(out.status.success(), "the phone confirmed the pairing: {said}");
    assert!(said.lines().any(|l| l.starts_with("comparing ") && l.len() == "comparing ".len() + 6), "{said}");
    assert!(said.contains(&format!("paired grant=1 projects={} say=false decides=false", GRANTED[0])), "{said}");
    assert!(said.contains(&format!("projects {}", GRANTED[0])), "only the granted project: {said}");
    assert!(ends.contains(&End::Answered("read")), "a verified Overview was served: {ends:?}");
    assert!(!ends.iter().any(|e| matches!(e, End::Failed(_))), "{ends:?}");
    let registry = bus.snapshot_text().unwrap();
    assert!(registry.contains(GRANTED[0]), "the registration is in the authority's registry: {registry}");
}
