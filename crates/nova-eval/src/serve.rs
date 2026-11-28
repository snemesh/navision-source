// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The stand-in service on a socket, where `nova-dispatch` finds it
//! (`NOVA_AGENT_SOCKET`): a thread takes connections, one thread per
//! connection reads a request a line and writes its reply, as nova-agentd
//! does ([`nova_agent::wire`]). Dropped, it stops and the socket goes.

use crate::world::World;
use nova_agent::wire::{Message, Request};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
};

pub struct Served {
    path: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Served {
    /// `world` served at `path` from now on.
    pub fn start(world: Arc<Mutex<World>>, path: &Path) -> std::io::Result<Served> {
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new().name("nova-eval-service".into()).spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let world = world.clone();
                let _ = std::thread::Builder::new().name("nova-eval-client".into()).spawn(move || talk(&world, stream));
            }
        })?;
        Ok(Served { path: path.to_path_buf(), stop })
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The accepting thread wakes up with this connection and sees the stop.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// One connection: a request a line, a reply a line, until it closes.
fn talk(world: &Mutex<World>, stream: UnixStream) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let reply = match serde_json::from_str::<Request>(&line) {
            Ok(req) => world.lock().unwrap_or_else(PoisonError::into_inner).handle(req),
            Err(err) => Message::Error { message: format!("unreadable request: {err}") },
        };
        let Ok(mut text) = serde_json::to_string(&reply) else { return };
        text.push('\n');
        if out.write_all(text.as_bytes()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::Setup;

    #[test]
    fn the_service_answers_on_its_socket_as_nova_agentd() {
        let path = std::env::temp_dir().join(format!("nova-eval-serve-{}.sock", std::process::id()));
        let world = Arc::new(Mutex::new(World::new(&Setup::default(), "claude", None).unwrap()));
        let served = Served::start(world.clone(), &path).unwrap();
        let (mut client, _) = nova_agent::client::Client::connect(&path, None).unwrap();
        assert!(matches!(client.request(&Request::List).unwrap(), Message::Sessions { sessions, .. } if sessions.len() == 1));
        assert!(client.request(&Request::Close { id: 1 }).is_err(), "an error reply comes back as the error");
        assert_eq!(world.lock().unwrap().seen().len(), 2);
        drop(served);
        assert!(!path.exists());
    }
}
