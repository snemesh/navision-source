// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's side: connect to a server whose fingerprint came over
//! SSH, say hello, and use the channels.

use crate::{
    cert::{provider, Pinned},
    stream::{self, Incoming, Receiver, Sender},
    transport, Error,
};
use nova_remote_protocol::{wire, Answer, Channel, Hello, PointerMotion, ALPN};
use std::{net::SocketAddr, sync::Arc};

/// A connected client, after the server's [`Answer`].
#[derive(Debug)]
pub struct Client {
    pub conn: quinn::Connection,
    /// The control channel after the handshake: `ClientControl` out,
    /// `ServerControl` in.
    pub control: (Sender, Receiver),
    endpoint: quinn::Endpoint,
}

impl Client {
    /// Connect to `addr`, accept only the certificate of `fingerprint`
    /// (SHA-256 hex), and send `hello` on the control channel. The server
    /// answers with a welcome or a refusal; after a refusal it closes the
    /// connection.
    pub async fn connect(addr: SocketAddr, fingerprint: &str, hello: &Hello) -> Result<(Answer, Client), Error> {
        let tls = rustls::ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned::new(fingerprint)))
            .with_no_client_auth();
        let mut tls = tls;
        tls.alpn_protocols = vec![ALPN.to_vec()];
        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(|e| Error::Protocol(format!("TLS setup: {e}")))?;
        let mut config = quinn::ClientConfig::new(Arc::new(crypto));
        config.transport_config(transport::config());
        let bind: SocketAddr = if addr.is_ipv6() { "[::]:0".parse().expect("an address") } else { "0.0.0.0:0".parse().expect("an address") };
        let endpoint = quinn::Endpoint::client(bind)?;
        // The name is not checked: the certificate is pinned by fingerprint.
        let conn = endpoint.connect_with(config, addr, "nova-remote")?.await?;
        let (mut send, mut recv) = stream::open_bi(&conn, Channel::Control).await?;
        send.send(hello).await?;
        let answer = recv.next::<Answer>().await?.ok_or_else(|| Error::Protocol("closed the control channel without an answer".into()))?;
        Ok((answer, Client { conn, control: (send, recv), endpoint }))
    }

    /// Open the input channel (keys, buttons, scrolling).
    pub async fn input(&self) -> Result<Sender, Error> {
        stream::open_uni(&self.conn, Channel::Input).await
    }

    /// Send pointer motion as a datagram: lost or late ones are replaced
    /// by the next.
    pub fn pointer(&self, motion: &PointerMotion) -> Result<(), Error> {
        self.conn.send_datagram(wire::encode(motion)?.into())?;
        Ok(())
    }

    /// The next channel the server opens: the model, a window, blobs.
    pub async fn accept(&self) -> Result<Incoming, Error> {
        stream::accept(&self.conn).await
    }

    /// Leave: the connection closes at once, and the endpoint after the
    /// peer heard it.
    pub async fn close(self) {
        self.conn.close(0u32.into(), b"bye");
        self.endpoint.wait_idle().await;
    }
}
