// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A server and a client in one process, over loopback.

use super::*;
use crate::{cert::Identity, Client};
use nova_remote_protocol::{
    hello::{Refusal, Welcome},
    surface::{self, SurfaceId},
    Auth, Input, Key, Peer as Who, ServerControl,
};

fn welcome() -> Answer {
    Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: "t2".into(), server: Who::default() })
}

async fn serve(id: &Identity) -> (quinn::Endpoint, SocketAddr) {
    let ep = endpoint("127.0.0.1:0".parse().unwrap(), id).unwrap();
    let addr = ep.local_addr().unwrap();
    (ep, addr)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_is_welcomed_and_every_channel_works() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let server = tokio::spawn(async move {
        let pending = hello(ep.accept().await.unwrap()).await.unwrap();
        assert_eq!(pending.hello.auth, Auth::Token("tok".into()));
        let mut peer = pending.answer(welcome()).await.unwrap().unwrap();
        // Input on a one-way stream the client opened.
        let mut input = peer.accept().await.unwrap();
        assert_eq!((input.channel, input.send.is_none()), (Channel::Input, true));
        assert_eq!(input.recv.next::<Input>().await.unwrap(), Some(Input::Key { key: Key(30), pressed: true, time: 1 }));
        assert_eq!(peer.pointer().await.unwrap().seq, 7);
        // A window: pixels out, feedback back on the same stream.
        let (mut send, mut recv) = peer.open(Channel::Surface(SurfaceId(3))).await.unwrap();
        send.send(&surface::ToClient::Gone { id: SurfaceId(3) }).await.unwrap();
        let back = recv.next::<surface::ToServer>().await.unwrap();
        assert_eq!(back, Some(surface::ToServer::Presented { id: SurfaceId(3), serial: 1 }));
        peer.control.0.send(&ServerControl::Ticket("t3".into())).await.unwrap();
        peer.conn.closed().await;
    });
    let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
    let (answer, mut client) = Client::connect(addr, &id.fingerprint(), &hello).await.unwrap();
    assert_eq!(answer, welcome());
    let mut input = client.input().await.unwrap();
    input.send(&Input::Key { key: Key(30), pressed: true, time: 1 }).await.unwrap();
    client.pointer(&PointerMotion { seq: 7, x: 1.0, y: 2.0, time: 3 }).unwrap();
    let window = client.accept().await.unwrap();
    assert_eq!(window.channel, Channel::Surface(SurfaceId(3)));
    let (mut send, mut recv) = (window.send.unwrap(), window.recv);
    assert_eq!(recv.next::<surface::ToClient>().await.unwrap(), Some(surface::ToClient::Gone { id: SurfaceId(3) }));
    send.send(&surface::ToServer::Presented { id: SurfaceId(3), serial: 1 }).await.unwrap();
    assert_eq!(client.control.1.next::<ServerControl>().await.unwrap(), Some(ServerControl::Ticket("t3".into())));
    client.close().await;
    server.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_reaches_the_client() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let server = tokio::spawn(async move {
        let pending = hello(ep.accept().await.unwrap()).await.unwrap();
        assert!(pending.answer(Answer::Refused(Refusal::Auth)).await.unwrap().is_none());
    });
    let hello = Hello::new(Auth::Token("old".into()), Who::default(), vec![]);
    let (answer, client) = Client::connect(addr, &id.fingerprint(), &hello).await.unwrap();
    assert_eq!(answer, Answer::Refused(Refusal::Auth));
    client.close().await;
    server.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_certificate_is_not_trusted() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let other = Identity::generate("localhost").unwrap();
    tokio::spawn(async move {
        // The handshake fails on the client's side; the server sees an error.
        if let Some(incoming) = ep.accept().await {
            assert!(hello(incoming).await.is_err());
        }
    });
    let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
    let err = Client::connect(addr, &other.fingerprint(), &hello).await.unwrap_err();
    assert!(matches!(err, crate::Error::Connection(_)), "{err}");
}

/// A client that makes the connection and then says nothing, as
/// [`Client::connect`] makes it up to its hello.
async fn silent(addr: SocketAddr, fingerprint: &str) -> (quinn::Endpoint, quinn::Connection) {
    let mut tls = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(crate::cert::Pinned::new(fingerprint)))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut config = quinn::ClientConfig::new(Arc::new(quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap()));
    config.transport_config(transport::config());
    let endpoint = quinn::Endpoint::client("0.0.0.0:0".parse().unwrap()).unwrap();
    let conn = endpoint.connect_with(config, addr, "nova-remote").unwrap().await.unwrap();
    (endpoint, conn)
}

/// A connection that says nothing is closed when its time for the hello
/// is over, whatever the keep-alives say (#2405: it outlived the idle
/// timeout, 40 s and on, holding its task).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_says_no_hello_is_closed_in_time() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let within = Duration::from_millis(300);
    let server = tokio::spawn(async move { hello_within(ep.accept().await.unwrap(), within).await.map(|_| ()) });
    let (_endpoint, conn) = silent(addr, &id.fingerprint()).await;
    let waited = tokio::time::timeout(Duration::from_secs(20), server).await;
    let err = waited.expect("its task ends by itself").unwrap().unwrap_err();
    assert!(err.to_string().contains("no hello within"), "{err}");
    let closed = tokio::time::timeout(Duration::from_secs(20), conn.closed()).await.expect("the client hears it");
    assert!(matches!(&closed, quinn::ConnectionError::ApplicationClosed(c) if c.reason.as_ref() == b"no hello in time"), "{closed}");
}

/// A stream opened and left without a hello on it is no hello either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_control_channel_left_without_a_hello_is_closed_in_time() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let server = tokio::spawn(async move { hello_within(ep.accept().await.unwrap(), Duration::from_millis(300)).await.map(|_| ()) });
    let (_endpoint, conn) = silent(addr, &id.fingerprint()).await;
    let _control = stream::open_bi(&conn, Channel::Control).await.unwrap();
    let waited = tokio::time::timeout(Duration::from_secs(20), server).await;
    assert!(waited.expect("its task ends by itself").unwrap().is_err());
}

/// The hello's time is over once it is said: a welcomed client stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_said_hello_is_not_closed_when_that_time_is_over() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let within = Duration::from_millis(300);
    let server = tokio::spawn(async move {
        let pending = hello_within(ep.accept().await.unwrap(), within).await.unwrap();
        let peer = pending.answer(welcome()).await.unwrap().unwrap();
        peer.conn.closed().await;
    });
    let hello = Hello::new(Auth::Token("tok".into()), Who::default(), vec![]);
    let (answer, client) = Client::connect(addr, &id.fingerprint(), &hello).await.unwrap();
    assert_eq!(answer, welcome());
    tokio::time::sleep(within * 3).await;
    assert_eq!(client.conn.close_reason(), None, "still connected");
    client.close().await;
    server.await.unwrap();
}

/// A refused client that reads its answer late, after the server closed,
/// still reads it; and one that stays connected is closed at once, not
/// kept by the keep-alives past the idle timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_client_is_closed_and_still_reads_the_refusal() {
    let id = Identity::generate("localhost").unwrap();
    let (ep, addr) = serve(&id).await;
    let server = tokio::spawn(async move {
        let pending = hello(ep.accept().await.unwrap()).await.unwrap();
        let answered = tokio::time::timeout(Duration::from_secs(20), pending.answer(Answer::Refused(Refusal::Auth))).await;
        (answered.map(|a| a.unwrap().is_none()), ep)
    });
    let (_endpoint, conn) = silent(addr, &id.fingerprint()).await;
    let (mut send, mut recv) = stream::open_bi(&conn, Channel::Control).await.unwrap();
    send.send(&Hello::new(Auth::Token("wrong".into()), Who::default(), vec![])).await.unwrap();
    let (answered, _ep) = server.await.unwrap();
    assert_eq!(answered.ok(), Some(true), "the refusal is answered and its connection let go while the client stays");
    let closed = tokio::time::timeout(Duration::from_secs(20), conn.closed()).await.expect("the client hears the close");
    assert!(matches!(&closed, quinn::ConnectionError::ApplicationClosed(c) if c.reason.as_ref() == b"refused"), "{closed}");
    assert_eq!(recv.next::<Answer>().await.unwrap(), Some(Answer::Refused(Refusal::Auth)), "read after the close");
}
