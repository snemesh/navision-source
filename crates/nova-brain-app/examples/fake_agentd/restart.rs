// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A restart as the clients see it: a connection to `SOCKET.drop` cuts
//! every client's connection at once, while the world — journals,
//! sessions, voice companions — stays, as the real nova-agentd keeps them
//! on disk across a restart (`scripts/check-talk-service-restart`).

use std::{
    collections::HashMap,
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{LazyLock, Mutex},
};

/// The clients' connections by client number, to cut them.
static OPEN: LazyLock<Mutex<HashMap<u64, UnixStream>>> = LazyLock::new(Default::default);

/// Client `client` connected on `stream`.
pub(crate) fn opened(client: u64, stream: &UnixStream) {
    if let Ok(s) = stream.try_clone() {
        OPEN.lock().unwrap().insert(client, s);
    }
}

/// Client `client` went by itself.
pub(crate) fn closed(client: u64) {
    OPEN.lock().unwrap().remove(&client);
}

/// Cut every connection now: each client reads its end.
fn cut_all() -> usize {
    let open: Vec<UnixStream> = OPEN.lock().unwrap().drain().map(|(_, s)| s).collect();
    for s in &open {
        let _ = s.shutdown(Shutdown::Both);
    }
    open.len()
}

/// Listens on `SOCKET.drop` on a thread of its own: each connection there
/// is a restart.
pub(crate) fn listen(socket: &Path) {
    let path = socket.with_extension("sock.drop");
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else { return };
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            eprintln!("fake nova-agentd: restart, {} connections cut", cut_all());
            drop(stream);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_cuts_the_clients_connections() {
        let (mine, theirs) = UnixStream::pair().unwrap();
        opened(7, &mine);
        assert!(cut_all() >= 1);
        let mut buf = [0u8; 1];
        assert_eq!(std::io::Read::read(&mut &theirs, &mut buf).unwrap(), 0, "the client reads its end");
        closed(7);
    }
}
