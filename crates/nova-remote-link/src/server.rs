// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's side: an endpoint with its identity, a connection's
//! hello, and the channels of a welcomed client.

use crate::{
    cert::{provider, Identity},
    stream::{self, Incoming, Receiver, Sender},
    transport, Error,
};
use nova_remote_protocol::{wire, Answer, Channel, Hello, PointerMotion, ALPN};
use std::{net::SocketAddr, sync::Arc, time::Duration};

/// A QUIC endpoint on `bind` (UDP) that presents `identity`.
pub fn endpoint(bind: SocketAddr, identity: &Identity) -> Result<quinn::Endpoint, Error> {
    let (chain, key) = identity.chain();
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(|e| Error::Protocol(format!("TLS setup: {e}")))?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    config.transport_config(transport::config());
    Ok(quinn::Endpoint::server(config, bind)?)
}

/// A connection that said hello and waits for its answer.
#[derive(Debug)]
pub struct Pending {
    pub hello: Hello,
    pub remote: SocketAddr,
    conn: quinn::Connection,
    control: (Sender, Receiver),
}

/// How long a connection has for its hello once it is made. Why: the
/// endpoint's own keep-alive ([`transport::KEEP_ALIVE`]) keeps a client that
/// connects and says nothing alive, so the idle timeout never ends it and
/// its task and connection would stay for as long as the service runs. What
/// it cuts: nothing that works — the client sends its hello, one small
/// message, right after the handshake ([`crate::Client::connect`]), so on
/// any network that carried the handshake it is here within a round trip
/// or two; ten seconds is that with a wide margin for a loaded server or a
/// line that loses packets. When it fires the connection is closed and the
/// client reads «no hello in time»; one that was only slow connects again.
pub const HELLO_WITHIN: Duration = Duration::from_secs(10);

/// Take a connection and read its hello: the first stream the client
/// opens is the control channel, and its first message the [`Hello`]. It
/// has [`HELLO_WITHIN`] for that.
pub async fn hello(incoming: quinn::Incoming) -> Result<Pending, Error> {
    hello_within(incoming, HELLO_WITHIN).await
}

async fn hello_within(incoming: quinn::Incoming, within: Duration) -> Result<Pending, Error> {
    let conn = incoming.await?;
    let remote = conn.remote_address();
    let said = async {
        let (send, recv) = conn.accept_bi().await?;
        let (channel, send, mut recv) = stream::accepted_bi(send, recv).await?;
        if channel != Channel::Control {
            conn.close(1u32.into(), b"control first");
            return Err(Error::Protocol(format!("opened {channel:?} before the control channel")));
        }
        let Some(hello) = recv.next::<Hello>().await? else {
            return Err(Error::Protocol("closed the control channel before saying hello".into()));
        };
        Ok((hello, send, recv))
    };
    let Ok(said) = tokio::time::timeout(within, said).await else {
        conn.close(2u32.into(), b"no hello in time");
        return Err(Error::Protocol(format!("{remote} said no hello within {within:?}")));
    };
    let (hello, send, recv) = said?;
    Ok(Pending { hello, remote, conn, control: (send, recv) })
}

impl Pending {
    /// Answer the hello: a welcome makes the connection a [`Peer`]; a
    /// refusal is sent and the connection closed.
    pub async fn answer(self, answer: Answer) -> Result<Option<Peer>, Error> {
        let Pending { conn, control: (mut send, recv), .. } = self;
        send.send(&answer).await?;
        match answer {
            Answer::Welcome(_) => Ok(Some(Peer { conn, control: (send, recv) })),
            Answer::Refused(_) => {
                // Wait until the client has the refusal, then close: the
                // keep-alives ([`crate::transport::KEEP_ALIVE`]) keep a client
                // that stays from ever being idle, so the idle timeout would
                // not end it. A client that vanished ends this by that timeout.
                send.close().await;
                conn.close(3u32.into(), b"refused");
                Ok(None)
            }
        }
    }
}

/// A welcomed client.
#[derive(Debug)]
pub struct Peer {
    pub conn: quinn::Connection,
    /// `ServerControl` out, `ClientControl` in.
    pub control: (Sender, Receiver),
}

impl Peer {
    /// Open a two-way channel to the client: the model, a window, blobs.
    pub async fn open(&self, channel: Channel) -> Result<(Sender, Receiver), Error> {
        stream::open_bi(&self.conn, channel).await
    }

    /// The next channel the client opens (input).
    pub async fn accept(&self) -> Result<Incoming, Error> {
        stream::accept(&self.conn).await
    }

    /// The next pointer datagram; one that does not read is skipped.
    pub async fn pointer(&self) -> Result<PointerMotion, Error> {
        loop {
            let bytes = self.conn.read_datagram().await?;
            match wire::decode::<PointerMotion>(&bytes) {
                Ok(motion) => return Ok(motion),
                Err(err) => tracing::debug!(%err, "remote: skipped a pointer datagram"),
            }
        }
    }
}

#[cfg(test)]
mod tests;
