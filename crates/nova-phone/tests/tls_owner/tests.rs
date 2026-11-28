// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual TLS/socket scenarios. No application wire, registration or Hub admission.
use super::{EPOCH, PROFILE, adapter::{self, Channel, Mode, Report, EXPORTER_LABEL, MARKER}, certs::{self, Certificates, Kind},
    policy::Declaration, sockets, Result};
use rustls::{ClientConfig, ServerConfig, Connection};
use std::{io::{Read, Write}, sync::{Arc, atomic::{AtomicUsize, Ordering}}, thread};

pub(super) struct Run { pub client: Result<Report>, pub owner: Result<Report>, pub effects: usize, pub ciphertext: Vec<u8> }
pub(super) fn exchange(client: Arc<ClientConfig>, owner: Arc<ServerConfig>, mode: Mode, replay: Option<[u8;32]>, second: bool) -> Run {
    let (a,b,relay) = sockets::relayed(); let effects = Arc::new(AtomicUsize::new(0)); let observed = effects.clone();
    let thread = thread::spawn(move || Channel::owner(b, owner)?.owner_probe(&observed));
    let client = Channel::client(a, client).and_then(|c| c.client_probe(mode, replay, second));
    let owner = thread.join().unwrap(); let ciphertext = relay.finish();
    Run { client, owner, ciphertext, effects: effects.load(Ordering::SeqCst) }
}
#[test]
fn actual_owner_tls_through_opaque_relay_exporters_agree_and_fresh_connections_differ() {
    let certs = Certificates::make(Kind::Valid);
    let digest = |bytes: &[u8]| ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter()
        .map(|b| format!("{b:02x}")).collect::<String>();
    let declaration = Declaration::valid(&certs.spki);
    println!("TLS_FIXTURE_METADATA {}", serde_json::json!({"public_fixture_keys_only":true,
        "ca_sha256":digest(certs.ca.as_ref()), "leaf_sha256":digest(certs.leaf.as_ref()), "spki_sha256":digest(&certs.spki),
        "declaration_sha256":digest(&declaration.text), "declaration_signature_sha256":digest(&declaration.signature),
        "root_public":certs::ROOT_PUBLIC, "profile":PROFILE, "epoch":EPOCH}));
    let (client, owner) = adapter::configs(); let mut previous = None;
    for mode in [Mode::Intent, Mode::Ceremony, Mode::Intent] {
        let run = exchange(client.clone(), owner.clone(), mode, None, false);
        let c = run.client.unwrap(); let s = run.owner.unwrap();
        assert_eq!(c.exporter, s.exporter); assert_ne!(previous, Some(c.exporter)); previous = Some(c.exporter);
        assert!(c.clean_close && s.clean_close && c.full_handshake && s.full_handshake);
        assert_eq!((c.accepted, s.accepted, run.effects), (1,1,1));
        assert!(!run.ciphertext.windows(MARKER.len()).any(|b| b == MARKER), "opaque relay captured only TLS records");
    }
}
#[test]
fn signed_fixture_declaration_rejects_wrong_root_signature_purpose_profile_epoch_and_shape() {
    let certs = Certificates::make(Kind::Valid);
    for declaration in [Declaration::fixture(&certs.spki, "request-auth", PROFILE, EPOCH),
        Declaration::fixture(&certs.spki, "owner-transport", "other-profile", EPOCH),
        Declaration::fixture(&certs.spki, "owner-transport", PROFILE, "other-epoch")] {
        assert!(adapter::client_config(&certs, &declaration, EPOCH).is_err());
    }
    let other = Certificates::make(Kind::OtherSpki);
    assert!(adapter::client_config(&certs, &Declaration::valid(&other.spki), EPOCH).is_err());
    let valid = Declaration::valid(&certs.spki);
    assert!(adapter::client_config(&certs, &valid, "expected-new-epoch").is_err());
    let mut bad = valid.clone(); bad.signature[0] ^= 1; assert!(bad.verify(EPOCH, &certs.spki).is_err());
    let mut bad = valid.clone();
    bad.signature = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[42;32]).unwrap().sign(&bad.text).as_ref().to_vec();
    assert!(bad.verify(EPOCH, &certs.spki).is_err());
    for suffix in [b"epoch=duplicate\n".as_slice(), b"unknown=extra\n", b"\0"] {
        let mut bad = valid.clone(); bad.text.extend(suffix); bad.signature = certs::root().sign(&bad.text).as_ref().to_vec();
        assert!(bad.verify(EPOCH, &certs.spki).is_err());
    }
}
#[test]
fn standard_certificate_checks_cannot_be_bypassed_by_matching_spki_pin() {
    let good = Certificates::make(Kind::Valid);
    let client = Arc::new(adapter::client_config(&good, &Declaration::valid(&good.spki), EPOCH).unwrap());
    for kind in [Kind::OtherSpki, Kind::WrongName, Kind::Expired, Kind::Future, Kind::ClientEku, Kind::OtherCa] {
        let bad = Certificates::make(kind);
        let run = exchange(client.clone(), Arc::new(adapter::server_config(&bad).unwrap()), Mode::Intent, None, false);
        assert!(run.client.is_err(), "{kind:?} client unexpectedly accepted"); assert!(run.owner.is_err()); assert_eq!(run.effects, 0);
        println!("certificate-negative {kind:?}: rejected before fixture consumer");
    }
}
#[test]
fn pre_finished_exporter_and_adapter_app_writes_are_denied_and_socket_closes() {
    let (client, server) = adapter::configs();
    assert!(!client.enable_early_data && server.max_early_data_size == 0 && server.send_tls13_tickets == 0);
    assert!(!server.session_storage.can_cache() && !server.ticketer.enabled());
    let (a,mut b) = sockets::pair(); let mut channel = Channel::client(a, client).unwrap();
    assert!(channel.tls.export_keying_material([0;32], EXPORTER_LABEL, Some(&[])).is_err());
    let Connection::Client(conn) = &mut channel.tls else { unreachable!() }; assert!(conn.early_data().is_none());
    assert!(channel.send(b"early fixture application data").is_err());
    let mut bytes = vec![]; b.read_to_end(&mut bytes).unwrap(); assert!(bytes.is_empty(), "adapter never invoked rustls plaintext writer");
}
#[test]
fn exporter_replay_substitution_and_second_intent_never_create_a_second_effect() {
    let (client,owner) = adapter::configs();
    let first = exchange(client.clone(), owner.clone(), Mode::Intent, None, false); let old = first.client.unwrap().exporter;
    for replay in [old, [0;32]] {
        let run = exchange(client.clone(), owner.clone(), Mode::Intent, Some(replay), false);
        assert!(run.client.is_err() && run.owner.is_err()); assert_eq!(run.effects, 0);
    }
    let run = exchange(client, owner, Mode::Intent, None, true);
    assert!(run.client.is_err() || run.owner.is_err()); assert!(run.effects <= 1);
}
#[test]
fn wrong_exporter_label_context_differs_and_abrupt_owner_eof_is_not_success() {
    let (client,owner) = adapter::configs(); let (a,b,relay) = sockets::relayed();
    let thread = thread::spawn(move || -> Result<()> {
        let mut c = Channel::owner(b,owner)?; c.handshake()?;
        let expected = c.exporter.unwrap();
        assert_ne!(expected, c.tls.export_keying_material([0;32], b"WRONG-EXPORTER-LABEL", Some(&[])).unwrap());
        assert_ne!(expected, c.tls.export_keying_material([0;32], EXPORTER_LABEL, Some(b"wrong-context")).unwrap());
        c.send(&expected)?; let mut request = vec![0;33+MARKER.len()]; c.read_exact(&mut request)?;
        c.send(b"OK")?; Ok(()) // Intentionally drop without close_notify.
    });
    assert!(Channel::client(a, client).unwrap().client_probe(Mode::Intent,None,false).is_err());
    thread.join().unwrap().unwrap(); relay.finish();
}
#[test]
fn raw_plaintext_before_tls_is_rejected_on_actual_socket() {
    let (_,owner) = adapter::configs(); let (mut a,b,relay) = sockets::relayed();
    let effects = Arc::new(AtomicUsize::new(0)); let seen = effects.clone();
    let thread = thread::spawn(move || Channel::owner(b,owner).unwrap().owner_probe(&seen));
    a.write_all(b"plaintext-intent-before-TLS").unwrap(); let _ = a.shutdown(std::net::Shutdown::Both);
    assert!(thread.join().unwrap().is_err()); assert_eq!(effects.load(Ordering::SeqCst),0); relay.finish();
}

#[test]
fn renewed_certificate_with_same_endorsed_spki_passes_standard_policy() {
    let (client, _) = adapter::configs(); let original = Certificates::make(Kind::Valid); let renewed = Certificates::make(Kind::Renewed);
    assert_eq!(original.spki,renewed.spki); assert_ne!(original.leaf,renewed.leaf);
    let run = exchange(client, Arc::new(adapter::server_config(&renewed).unwrap()), Mode::Intent,None,false);
    assert!(run.client.is_ok() && run.owner.is_ok()); assert_eq!(run.effects,1);
}

#[test]
fn ciphertext_write_guard_covers_post_handshake_probe_and_close_records() {
    let (config,owner)=adapter::configs();let (a,b,relay)=sockets::relayed();let raw=Arc::new(b.try_clone().unwrap());
    let writes=Arc::new(AtomicUsize::new(0));let count=writes.clone();let seen=Arc::new(AtomicUsize::new(0));
    let thread=thread::spawn(move|| {
        let mut channel=Channel::owner(b,owner).unwrap();channel.handshake().unwrap();
        channel.guard(Arc::new(move |bytes| {count.fetch_add(1,Ordering::SeqCst);let mut socket=&*raw;socket.write_all(bytes)?;Ok(bytes.len())}));
        channel.owner_probe(&seen)
    });
    Channel::client(a,config).unwrap().client_probe(Mode::Intent,None,false).unwrap();thread.join().unwrap().unwrap();relay.finish();
    assert!(writes.load(Ordering::SeqCst)>0);
}
