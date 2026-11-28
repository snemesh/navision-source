// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual hostile peers/terminating relay. Unsigned probes are NOT device/owner application proof.
use super::{EPOCH, PROFILE, adapter::{self, Channel, Mode, MARKER}, certs::{Certificates, Kind}, policy::Declaration,
    sockets, tests::exchange, Result};
use rustls::{Connection, ClientConfig, RootCertStore, SignatureAlgorithm, SignatureScheme,
    sign::{CertifiedKey, Signer, SigningKey, SingleCertAndKey}};
use std::{io::Write, sync::{Arc, atomic::{AtomicUsize, Ordering}}, thread};

#[test]
fn tls12_only_and_wrong_alpn_peers_are_refused_before_fixture_consumer() {
    let (client, owner) = adapter::configs(); let mut wrong = (*client).clone(); wrong.alpn_protocols = vec![b"wrong-profile".to_vec()];
    let run = exchange(Arc::new(wrong), owner.clone(), Mode::Intent, None, false);
    assert!(run.client.is_err() && run.owner.is_err()); assert_eq!(run.effects,0);
    let certs = Certificates::make(Kind::Valid); let mut roots = RootCertStore::empty(); roots.add(certs.ca).unwrap();
    let mut tls12 = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS12]).unwrap().with_root_certificates(roots).with_no_client_auth();
    tls12.alpn_protocols = vec![PROFILE.as_bytes().to_vec()];
    let run = exchange(Arc::new(tls12), owner, Mode::Intent, None, false);
    assert!(run.client.is_err() && run.owner.is_err()); assert_eq!(run.effects,0);
}
#[derive(Debug)]
struct BrokenSigner(Box<dyn Signer>);
impl Signer for BrokenSigner {
    fn sign(&self, message: &[u8]) -> std::result::Result<Vec<u8>, rustls::Error> {
        let mut sig = self.0.sign(message)?; sig[0] ^= 1; Ok(sig)
    }
    fn scheme(&self) -> SignatureScheme { self.0.scheme() }
}
#[derive(Debug)]
struct BrokenKey(Arc<dyn SigningKey>);
impl SigningKey for BrokenKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        self.0.choose_scheme(offered).map(|signer| Box::new(BrokenSigner(signer)) as Box<dyn Signer>)
    }
    fn algorithm(&self) -> SignatureAlgorithm { self.0.algorithm() }
}
#[test]
fn forged_certificate_verify_is_rejected_even_with_valid_chain_and_endorsed_spki() {
    let certs = Certificates::make(Kind::Valid); let (client, _) = adapter::configs();
    let mut owner = adapter::server_config(&certs).unwrap();
    let real = rustls::crypto::ring::sign::any_supported_type(&certs.private).unwrap();
    let key = CertifiedKey::new(vec![certs.leaf], Arc::new(BrokenKey(real)));
    owner.cert_resolver = Arc::new(SingleCertAndKey::from(key));
    let run = exchange(client, Arc::new(owner), Mode::Intent, None, false);
    assert!(run.client.is_err() && run.owner.is_err()); assert_eq!(run.effects,0);
}
#[test]
fn rustls_prehandshake_plaintext_buffer_is_not_an_adapter_permission() {
    let (client,owner) = adapter::configs(); let (a,b,relay) = sockets::relayed();
    let effects = Arc::new(AtomicUsize::new(0)); let seen = effects.clone();
    let thread = thread::spawn(move || Channel::owner(b,owner).unwrap().owner_probe(&seen));
    let mut client = Channel::client(a,client).unwrap();
    client.tls.writer().write_all(b"pre-handshake-buffered-bypass-attempt").unwrap(); // Deliberately bypass consuming adapter.
    assert!(client.client_probe(Mode::Intent,None,false).is_err()); assert!(thread.join().unwrap().is_err());
    assert_eq!(effects.load(Ordering::SeqCst),0); relay.finish();
}

// Parse only the first clear TLS ClientHello to prove the hostile client actually offered PSK/0RTT.
// Not an application codec; all TLS interpretation/security decisions remain rustls.
fn hello_extensions(bytes: &[u8]) -> Vec<u16> {
    assert_eq!(bytes[0],22); assert_eq!(bytes[5],1);
    let length = |i: usize| usize::from(u16::from_be_bytes([bytes[i],bytes[i+1]]));
    let mut i = 5+4+2+32; i += 1+usize::from(bytes[i]); i += 2+length(i); i += 1+usize::from(bytes[i]);
    let end = i+2+length(i); i += 2; let mut extensions = vec![];
    while i < end { extensions.push(u16::from_be_bytes([bytes[i],bytes[i+1]])); i += 4+length(i+2); }
    assert_eq!(i,end); extensions
}
#[test]
fn real_cached_ticket_psk_and_zero_rtt_attempt_is_not_resumed_or_delivered_to_strict_owner() {
    let certs = Certificates::make(Kind::Valid);
    let mut hostile = adapter::client_config(&certs,&Declaration::valid(&certs.spki),EPOCH).unwrap();
    hostile.resumption = rustls::client::Resumption::in_memory_sessions(8); hostile.enable_early_data = true;
    let hostile = Arc::new(hostile);
    let mut issuer = adapter::server_config(&certs).unwrap();
    issuer.session_storage = rustls::server::ServerSessionMemoryCache::new(8); issuer.send_tls13_tickets = 2; issuer.max_early_data_size = 128;
    let warmup = exchange(hostile.clone(), Arc::new(issuer), Mode::Intent, None, false);
    assert!(warmup.client.is_ok() && warmup.owner.is_ok(), "hostile cache must receive an actual ticket");
    let strict = Arc::new(adapter::server_config(&certs).unwrap()); let (a,b,relay) = sockets::relayed();
    let effects = Arc::new(AtomicUsize::new(0)); let seen = effects.clone();
    let thread = thread::spawn(move || Channel::owner(b,strict).unwrap().owner_probe(&seen));
    let mut client = Channel::client(a,hostile).unwrap();
    let Connection::Client(conn) = &mut client.tls else { unreachable!() };
    conn.early_data().expect("real TLS ticket advertises early data").write_all(b"ZERO-RTT-MUST-NOT-BE-DELIVERED").unwrap();
    let client = client.client_probe(Mode::Intent,None,false).unwrap(); let owner = thread.join().unwrap().unwrap();
    assert!(client.full_handshake && owner.full_handshake); assert_eq!(effects.load(Ordering::SeqCst),1);
    assert_eq!(client.exporter,owner.exporter);
    let captured = relay.finish(); let extensions = hello_extensions(&captured);
    assert!(extensions.contains(&41) && extensions.contains(&42), "wire really offered PSK and early_data");
}

#[derive(Clone, Copy)]
enum Termination { Forward, ReplaceOwnerOnly, RewriteBoth }
fn terminating_relay(mode: Termination) -> (bool,bool,usize) {
    let (client_cfg,owner_cfg) = adapter::configs(); let (client_socket,front) = sockets::pair(); let (back,owner_socket) = sockets::pair();
    let effects = Arc::new(AtomicUsize::new(0)); let seen = effects.clone();
    let owner_config = owner_cfg.clone();
    let owner = thread::spawn(move || Channel::owner(owner_socket,owner_config).unwrap().owner_probe(&seen));
    let relay_client = client_cfg.clone();
    let relay = thread::spawn(move || -> Result<()> {
        // Deliberately compromised PUBLIC fixture transport key, not the opaque relay implementation.
        let mut front = Channel::owner(front,owner_cfg)?; front.handshake()?;
        let mut back = Channel::client(back,relay_client)?; back.handshake()?;
        let f = front.exporter.unwrap(); let b = back.exporter.unwrap(); assert_ne!(f,b);
        let mut probe = [0;32]; back.read_exact(&mut probe)?; assert_eq!(probe,b);
        front.send(if matches!(mode,Termination::Forward) { &probe } else { &f })?;
        let mut request = vec![0;33+MARKER.len()]; front.read_exact(&mut request)?;
        assert_eq!(request[1..33],f);
        if matches!(mode,Termination::RewriteBoth) { request[1..33].copy_from_slice(&b); }
        back.send(&request)?; let mut answer = [0;2]; back.read_exact(&mut answer)?;
        back.expect_clean_end()?; back.close()?; front.send(&answer)?; front.close()?; front.expect_clean_end()
    });
    let client = Channel::client(client_socket,client_cfg).unwrap().client_probe(Mode::Intent,None,false);
    let relay_result = relay.join().unwrap(); let owner_result = owner.join().unwrap();
    (client.is_ok(),relay_result.is_ok() && owner_result.is_ok(),effects.load(Ordering::SeqCst))
}
#[test]
fn terminating_relay_cannot_forward_or_substitute_one_side_exporter() {
    for mode in [Termination::Forward,Termination::ReplaceOwnerOnly] {
        assert_eq!(terminating_relay(mode),(false,false,0));
    }
}
#[test]
fn compromised_fixture_key_can_rewrite_both_unsigned_probes_known_limit_not_application_authentication() {
    assert_eq!(terminating_relay(Termination::RewriteBoth),(true,true,1));
}
