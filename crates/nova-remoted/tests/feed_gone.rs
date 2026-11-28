// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's feed closing while a client is attached reaches the
//! hub (`hub.rs`: `Event::FeedClosed`): the client hears
//! `Bye(Leave::Stopping)`. The feed and the clients are named by counters of
//! their own, so a welcome after the feed connected does not make its
//! `FeedClosed` look like an old feed's.

use nova_remote_feed::{conn::Filled, Inbox, ToCompositor};
use nova_remote_link::Client;
use nova_remote_protocol::{
    control::{Leave, ServerControl},
    hello::{Attach, Screen},
    Answer, Auth, Hello, Peer,
};
use std::{
    io::{BufRead, BufReader, Write},
    os::{fd::AsFd, fd::AsRawFd, unix::net::UnixListener, unix::net::UnixStream},
    path::Path,
    time::Duration,
};

fn attach(door: &Path) -> Attach {
    let mut stream = UnixStream::connect(door).unwrap();
    stream.write_all(b"attach\n").unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compositor_gone_tells_the_client_and_is_met_anew() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("nova-remoted-feed-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("nova")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(dir.join("nova"), std::fs::Permissions::from_mode(0o700)).unwrap();
    // SAFETY: set before the daemon starts.
    unsafe { std::env::set_var("XDG_STATE_HOME", dir.join("state")) };
    let (feed, door) = (dir.join("nova").join("remote.sock"), dir.join("nova").join("remoted.sock"));

    // The compositor: accepts the feed and reads until `Attached`; the
    // test then shuts its socket, as a compositor that died.
    let listener = UnixListener::bind(&feed).unwrap();
    let (attached_tx, attached_rx) = std::sync::mpsc::channel();
    let (socket_tx, socket_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        let _ = socket_tx.send(stream.try_clone().unwrap());
        let mut inbox = Inbox::default();
        loop {
            match inbox.fill(stream.as_fd()) {
                Ok(Filled::Closed) => return,
                Ok(Filled::Bytes(_)) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    // Until the daemon writes, or the socket is shut.
                    let mut ready = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                    // SAFETY: one pollfd of a socket this thread owns.
                    unsafe { libc::poll(&mut ready, 1, -1) };
                }
                Err(e) => panic!("{e}"),
            }
            while let Some(msg) = inbox.read::<ToCompositor>() {
                if matches!(msg, Ok(ToCompositor::Attached { .. })) {
                    let _ = attached_tx.send(());
                }
            }
        }
    });

    let sound = nova_remoted::sound::Source::Fake(nova_remoted::sound::Fake::new(|| -> Box<dyn std::io::Read + Send> { Box::new(std::io::empty()) }));
    let opts = nova_remoted::Options { port: Some(0), bind: "127.0.0.1".parse().unwrap(), feed: feed.clone(), door: door.clone(), sound };
    let (port_tx, port_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nova_remoted::serve(opts, move |port| {
        let _ = port_tx.send(port);
    }));
    let port = port_rx.await.unwrap();
    let d = door.clone();
    let a = tokio::task::spawn_blocking(move || attach(&d)).await.unwrap();
    let screen = Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 60_000, primary: true };
    let hello = Hello::new(Auth::Token(a.token.clone()), Peer { host: "mac".into(), ..Peer::default() }, vec![screen.clone()]);
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let (answer, mut client) = Client::connect(addr, &a.fingerprint, &hello).await.unwrap();
    assert!(matches!(answer, Answer::Welcome(_)), "{answer:?}");
    tokio::task::spawn_blocking(move || attached_rx.recv_timeout(Duration::from_secs(20)).expect("Attached")).await.unwrap();

    // The compositor dies.
    socket_rx.recv().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
    let bye = tokio::time::timeout(Duration::from_secs(5), client.control.1.next::<ServerControl>()).await;
    assert!(
        matches!(bye, Ok(Ok(Some(ServerControl::Bye(Leave::Stopping))))),
        "the compositor went away: the client must hear Bye(Stopping) (hub.rs FeedClosed); heard {bye:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
