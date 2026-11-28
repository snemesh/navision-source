// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T33b. The `Welcome` of the first client after the daemon started: the
//! daemon meets the compositor only on that client's hello, and the
//! compositor says its `Session` (what it offers the client) as soon as the
//! daemon connects. The welcome must carry what it said, not the defaults
//! the daemon had before it heard it; a compositor that says nothing still
//! lets the client in.

use nova_remote_feed::{conn::Filled, Inbox, Outbox, ToCompositor, ToDaemon};
use nova_remote_link::Client;
use nova_remote_protocol::{
    hello::{Attach, Offers, Screen, Welcome},
    Answer, Auth, Hello, Peer,
};
use std::{
    io::{BufRead, BufReader, Write},
    os::{fd::AsFd, unix::net::UnixListener, unix::net::UnixStream},
    path::{Path, PathBuf},
    sync::Once,
    time::Duration,
};

/// The daemons of this file one after another: they keep their
/// certificate in the same state folder.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long after the daemon connects the busy compositor of the first
/// test says its `Session`: the daemon must wait for it longer than this
/// (and the test with a silent compositor takes as long as it waits).
const BUSY: Duration = Duration::from_millis(100);

/// A compositor on the feed socket that, once the daemon connects, waits
/// `after` and says `session` (as `nova-comp` does on a daemon's connect),
/// then only listens.
fn compositor(path: &Path, after: Duration, session: Option<ToDaemon>) {
    let listener = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        std::thread::sleep(after);
        stream.set_nonblocking(true).unwrap();
        let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
        if let Some(msg) = session {
            outbox.push(&msg, None).unwrap();
        }
        loop {
            outbox.flush(stream.as_fd()).unwrap();
            match inbox.fill(stream.as_fd()) {
                Ok(Filled::Closed) => return,
                Ok(Filled::Bytes(_)) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => panic!("{e}"),
            }
            while inbox.read::<ToCompositor>().is_some() {}
        }
    });
}

fn attach(door: &Path) -> Attach {
    let mut stream = UnixStream::connect(door).unwrap();
    stream.write_all(b"attach\n").unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

fn private(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
}

/// This run's folder; the state folder is set once, before any daemon.
fn base() -> PathBuf {
    static STATE: Once = Once::new();
    let base = std::env::temp_dir().join(format!("nova-remoted-t33b-{}", std::process::id()));
    STATE.call_once(|| {
        let _ = std::fs::remove_dir_all(&base);
        private(&base);
        // SAFETY: set once, before this process starts any daemon.
        unsafe { std::env::set_var("XDG_STATE_HOME", base.join("state")) };
    });
    base
}

/// A fresh daemon on its own sockets under `name`, with the compositor of
/// [`compositor`]; the first client's answer to its hello.
async fn first_answer(name: &str, after: Duration, session: Option<ToDaemon>) -> Answer {
    let dir = base().join(name);
    private(&dir);
    let (feed, door) = (dir.join("remote.sock"), dir.join("remoted.sock"));
    compositor(&feed, after, session);
    let fake = nova_remoted::sound::Fake::new(|| -> Box<dyn std::io::Read + Send> { Box::new(std::io::empty()) });
    let sound = nova_remoted::sound::Source::Fake(fake);
    let opts = nova_remoted::Options { port: Some(0), bind: "127.0.0.1".parse().unwrap(), feed, door: door.clone(), sound };
    let (port_tx, port_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nova_remoted::serve(opts, move |port| {
        let _ = port_tx.send(port);
    }));
    let port = port_rx.await.unwrap();
    let attach = tokio::task::spawn_blocking(move || attach(&door)).await.unwrap();
    let screen = Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true };
    let hello = Hello::new(Auth::Token(attach.token), Peer { host: "mac".into(), ..Peer::default() }, vec![screen]);
    let addr = format!("127.0.0.1:{port}").parse().unwrap();
    let connected = tokio::time::timeout(Duration::from_secs(20), Client::connect(addr, &attach.fingerprint, &hello));
    let (answer, client) = connected.await.expect("an answer within 20 s").unwrap();
    client.close().await;
    answer
}

fn welcome(answer: Answer) -> Welcome {
    match answer {
        Answer::Welcome(welcome) => welcome,
        other => panic!("the client is not let in: {other:?}"),
    }
}

/// The first client after the daemon started gets the offers the
/// compositor said in its `Session` (here a moment after the daemon
/// connected, as a busy compositor says it), and the session's name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_welcome_carries_the_compositors_offers() {
    let _one = ONE_AT_A_TIME.lock().await;
    let session = ToDaemon::Session { name: "nova-box".into(), build: "test".into(), offers: Offers { desk_input: true } };
    let welcome = welcome(first_answer("offers", BUSY, Some(session)).await);
    assert_eq!(welcome.server.offers, Offers { desk_input: true }, "the compositor's offers on the first connection");
    assert_eq!(welcome.session, "nova-box", "the compositor's name of the session on the first connection");
}

/// Guard: a compositor that says no `Session` (an older one) still lets
/// the first client in, with nothing offered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compositor_that_says_no_session_still_lets_the_client_in() {
    let _one = ONE_AT_A_TIME.lock().await;
    let welcome = welcome(first_answer("silent", Duration::ZERO, None).await);
    assert_eq!(welcome.server.offers, Offers::default());
    // Audit 06, item 14: the client compares its motion code with the server's.
    assert_eq!(welcome.server.motion, nova_remote_protocol::hello::MOTION, "the welcome says the server's motion code");
}
