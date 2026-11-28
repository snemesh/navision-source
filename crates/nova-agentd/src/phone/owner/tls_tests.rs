// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::phone::owner::tls_client::{config, transport_key};
use rustls::{pki_types::ServerName, ClientConfig, ClientConnection};

fn key() -> Vec<u8> { transport_key() }

fn client(pin: Id, alpn: &[u8]) -> ClientConfig { (*config(pin, alpn)).clone() }

/// The phone side over a socket: handshake, its exporter, then `f` on the TLS stream.
fn phone(socket: UnixStream, config: ClientConfig, f: impl FnOnce(&mut rustls::StreamOwned<ClientConnection, UnixStream>) + Send + 'static)
    -> std::thread::JoinHandle<io::Result<[u8; 32]>> {
    std::thread::spawn(move || {
        let conn = ClientConnection::new(Arc::new(config), ServerName::try_from(NAME).unwrap()).map_err(fail)?;
        let mut tls = rustls::StreamOwned::new(conn, socket);
        while tls.conn.is_handshaking() { tls.conn.complete_io(&mut tls.sock)?; }
        let exporter = tls.conn.export_keying_material([0; 32], EXPORTER_LABEL, Some(&[])).map_err(fail)?;
        f(&mut tls);
        Ok(exporter)
    })
}

#[test]
fn a_pinned_phone_and_the_owner_share_the_exporter_and_frames() {
    let transport = Transport::new(&key()).unwrap();
    let (a, b) = UnixStream::pair().unwrap();
    let peer = phone(a, client(transport.spki, ALPN), |tls| {
        tls.write_all(&[0, 0, 0, 3, 1, 2, 3]).unwrap();
        let mut back = [0; 6];
        tls.read_exact(&mut back).unwrap();
        assert_eq!(back, [0, 0, 0, 2, 9, 9]);
        tls.conn.send_close_notify();
        let _ = tls.flush();
    });
    let mut owner = Channel::new(b, &transport).unwrap();
    let exporter = owner.handshake().unwrap();
    assert_eq!(owner.read_frame(16).unwrap(), vec![1, 2, 3]);
    owner.write_frame(&[9, 9]).unwrap();
    owner.expect_clean_end().unwrap();
    assert_eq!(peer.join().unwrap().unwrap(), exporter, "one channel, one exporter");
}

#[test]
fn another_key_another_alpn_and_oversized_frames_are_refused() {
    let transport = Transport::new(&key()).unwrap();
    // The phone pins another computer: its handshake fails, the owner's too.
    let (a, b) = UnixStream::pair().unwrap();
    let peer = phone(a, client([7; 32], ALPN), |_| ());
    assert!(Channel::new(b, &transport).unwrap().handshake().is_err());
    assert!(peer.join().unwrap().is_err());
    // A peer offering another ALPN.
    let (a, b) = UnixStream::pair().unwrap();
    let peer = phone(a, client(transport.spki, b"nova-phone-fixture-tls13-d1"), |_| ());
    assert!(Channel::new(b, &transport).unwrap().handshake().is_err());
    assert!(peer.join().unwrap().is_err());
    // A header over the bound, and an empty one, are refused before any body.
    for header in [[0, 0, 0, 17], [0, 0, 0, 0]] {
        let (a, b) = UnixStream::pair().unwrap();
        let peer = phone(a, client(transport.spki, ALPN), move |tls| { let _ = tls.write_all(&header); let _ = tls.flush(); });
        let mut owner = Channel::new(b, &transport).unwrap();
        owner.handshake().unwrap();
        assert!(owner.read_frame(16).is_err(), "{header:?}");
        drop(owner);
        let _ = peer.join();
    }
}

#[test]
fn a_key_other_than_p256_is_refused() {
    let ed = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
    assert!(Transport::new(ed.as_ref()).is_err());
}
