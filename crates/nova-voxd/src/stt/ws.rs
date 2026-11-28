// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The WebSocket the realtime engines share: dialling with a bearer key,
//! and sending with a bound. What a failed handshake means for the user
//! is the engine's own (`refused`).

use futures_util::SinkExt;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Error, Message},
    MaybeTlsStream, WebSocketStream,
};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// One message on its way into the socket. Why: a message is at most 100 ms
/// of audio (3.2 KB) or a short control line, and the socket's buffer takes
/// it at once while the link lives; a send that waits is a link that went
/// away without a reset (Wi‑Fi dropped, a NAT forgot us), which TCP itself
/// would only notice after minutes. It does not grow with the dictation:
/// every message is the same size. What it cuts: the recognition, with
/// «… не принимает звук: проверьте сеть» in the orb; words already typed
/// stay. On a loaded machine the wait is for the kernel's buffer, not for
/// the engine's work, so load does not bring it near 10 s.
const SEND_WAIT: Duration = Duration::from_secs(10);

/// Opens `url` as `Bearer key` with `headers`; `who` names the engine in
/// errors, `refused` says what a failed handshake means.
pub async fn dial(url: &str, key: &str, headers: &[(&'static str, &str)], who: &str, refused: fn(&Error) -> String) -> Result<Socket, String> {
    // rustls panics on the first TLS handshake without a process-wide
    // crypto provider; installing twice is harmless.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut request = url.into_client_request().map_err(|_| format!("Неверный адрес {who}"))?;
    let bearer = format!("Bearer {}", key.trim()).parse().map_err(|_| format!("Некорректный ключ {who}"))?;
    request.headers_mut().insert("Authorization", bearer);
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().map_err(|_| format!("Неверный запрос к {who}"))?);
    }
    let (socket, _) = connect_async(request).await.map_err(|error| {
        tracing::warn!(%error, who, "vox: connect failed");
        refused(&error)
    })?;
    Ok(socket)
}

/// Sends `message`, within [`SEND_WAIT`].
pub async fn send<S>(socket: &mut WebSocketStream<S>, message: Message, who: &str) -> Result<(), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    tokio::time::timeout(SEND_WAIT, socket.send(message))
        .await
        .map_err(|_| format!("{who} не принимает звук: проверьте сеть"))?
        .map_err(|_| format!("Соединение с {who} прервано"))
}

/// What a failed handshake means when the engine says nothing of its own:
/// the network, TLS, or the status in plain words ([`crate::net::refusal`]).
pub fn handshake_error(error: &Error, who: &str) -> String {
    match error {
        Error::Http(response) => crate::net::refusal(who, response.status().as_u16(), response.body().as_deref().unwrap_or_default()),
        Error::Io(_) => format!("Нет связи с {who}: проверьте сеть"),
        Error::Tls(_) => format!("Не удалось установить защищённое соединение с {who}: проверьте сеть"),
        _ => format!("Не удалось подключиться к {who}: проверьте ключ и сеть"),
    }
}

/// A pair of connected sockets in memory, for the adapters' tests.
#[cfg(test)]
pub async fn sockets() -> (WebSocketStream<tokio::io::DuplexStream>, WebSocketStream<tokio::io::DuplexStream>) {
    use tokio_tungstenite::tungstenite::protocol::Role;
    let (client, server) = tokio::io::duplex(1 << 20);
    tokio::join!(WebSocketStream::from_raw_socket(client, Role::Client, None), WebSocketStream::from_raw_socket(server, Role::Server, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::http;

    #[test]
    fn handshake_errors_name_their_cause() {
        let status = |code: u16| Error::Http(Box::new(http::Response::builder().status(code).body(None).unwrap()));
        assert!(handshake_error(&status(401), "OpenAI").contains("ключ"));
        assert!(handshake_error(&status(429), "OpenAI").contains("OpenAI"));
        let refused = Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
        assert_eq!(handshake_error(&refused, "OpenAI"), "Нет связи с OpenAI: проверьте сеть");
    }

    /// The handshake config is what used to abort NovaOS (no crypto provider).
    #[test]
    fn tls_client_config_builds_after_provider_install() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let roots = rustls::RootCertStore::empty();
        let _config = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    }
}
