// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where `nova-remote attach` asks for a token: a Unix socket in the
//! user's private runtime folder (`nova_remote_feed::door_path`), so only
//! the user's own processes (an SSH session as that user) reach it. A
//! request is the line `attach`; the answer is one line of JSON, the
//! [`nova_remote_protocol::hello::Attach`] to print, or `{"error": …}`.

use crate::hub::Event;
use std::{io, path::Path};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixListener,
    sync::{mpsc, oneshot},
};

/// The longest request line: `attach` and a newline.
const REQUEST: u64 = 64;

/// Listen at `path` (replacing a socket a dead daemon left) and serve.
pub fn listen(path: &Path, events: mpsc::UnboundedSender<Event>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        nova_ipc::private_dirs(dir)?;
    }
    if std::os::unix::net::UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("{} already has a nova-remoted", path.display())));
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(serve(stream, events.clone()));
                }
                Err(err) => {
                    tracing::warn!(%err, "remote: the attach socket failed");
                    return;
                }
            }
        }
    });
    Ok(())
}

async fn serve(stream: tokio::net::UnixStream, events: mpsc::UnboundedSender<Event>) {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    if BufReader::new(read.take(REQUEST)).read_line(&mut line).await.is_err() {
        return;
    }
    let answer = match line.trim() {
        "attach" => {
            let (tx, rx) = oneshot::channel();
            let _ = events.send(Event::Attach(tx));
            match rx.await {
                Ok(Ok(attach)) => serde_json::to_string(&attach).unwrap_or_default(),
                Ok(Err(err)) => serde_json::json!({ "error": err }).to_string(),
                Err(_) => serde_json::json!({ "error": "nova-remoted is stopping" }).to_string(),
            }
        }
        other => serde_json::json!({ "error": format!("unknown request {other:?}") }).to_string(),
    };
    let _ = write.write_all(format!("{answer}\n").as_bytes()).await;
}
