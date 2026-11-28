// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the sound tests stand on: the log recorder, a compositor and a
//! daemon of their own, a client session that watches its streams, and the
//! fake source that gives bytes only when a test feeds them.

use nova_remote_feed::{conn::Filled, Inbox, Outbox, ToCompositor};
use nova_remote_link::{Channel, Client, Incoming, Receiver};
use nova_remote_protocol::{
    audio::{self, CHUNK_BYTES, PCM},
    control::{ClientControl, Leave, ServerControl},
    hello::{Attach, Screen},
    scene::Lenient,
    Answer, Auth, Hello, Input, Key, Peer,
};
use nova_remoted::sound::{Fake, Source};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::SocketAddr,
    os::{fd::AsFd, unix::net::UnixListener, unix::net::UnixStream},
    path::{Path, PathBuf},
    sync::{atomic::AtomicUsize, atomic::Ordering, mpsc, Arc, Mutex, Once},
    time::{Duration, Instant},
};


/// How long any one thing may take before the test calls it lost.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);
pub(crate) const CHUNK: usize = CHUNK_BYTES as usize;

// ---------------------------------------------------------------- logs

/// Every event the daemon logs, as "LEVEL message field=value ...": one
/// subscriber for the whole test binary, so only what is unique to a test
/// (a path, a pid) is looked for in it.
pub(crate) static LOGS: Mutex<Vec<(tracing::Level, String)>> = Mutex::new(Vec::new());

pub(crate) struct Recorder;

pub(crate) struct Line(String);

impl tracing::field::Visit for Line {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        let _ = write!(self.0, " {}={:?}", field.name(), value);
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        use std::fmt::Write;
        let _ = write!(self.0, " {}={}", field.name(), value);
    }
}

impl tracing::Subscriber for Recorder {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line(String::new());
        event.record(&mut line);
        LOGS.lock().unwrap().push((*event.metadata().level(), line.0));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Whether an event of `level` mentions every one of `words`.
pub(crate) fn logged(level: tracing::Level, words: &[&str]) -> bool {
    LOGS.lock().unwrap().iter().any(|(l, line)| *l == level && words.iter().all(|w| line.contains(w)))
}

// ---------------------------------------------------------- the setting

pub(crate) static SETUP: Once = Once::new();

/// One state folder for the binary (the server's certificate is made once
/// there), and the log recorder.
pub(crate) fn setup() {
    SETUP.call_once(|| {
        let state = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join("state");
        std::fs::create_dir_all(&state).unwrap();
        // SAFETY: inside the Once every test passes first, before any daemon
        // thread that reads it.
        unsafe { std::env::set_var("XDG_STATE_HOME", &state) };
        let _ = tracing::subscriber::set_global_default(Recorder);
    });
}

/// A folder of this test's own: its sockets and files.
pub(crate) fn dir(name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("nova")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(dir.join("nova"), std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

/// A compositor that answers on its feed socket from a thread (as in
/// `session.rs`).
pub(crate) struct Compositor {
    pub(crate) heard: mpsc::Receiver<ToCompositor>,
}

impl Compositor {
    pub(crate) fn listen(path: &Path) -> Self {
        let listener = UnixListener::bind(path).unwrap();
        let (heard_tx, heard) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let (mut inbox, mut outbox) = (Inbox::default(), Outbox::default());
            loop {
                outbox.flush(stream.as_fd()).unwrap();
                match inbox.fill(stream.as_fd()) {
                    Ok(Filled::Closed) => return,
                    Ok(Filled::Bytes(_)) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(e) => panic!("{e}"),
                }
                while let Some(msg) = inbox.read::<ToCompositor>() {
                    if heard_tx.send(msg.unwrap()).is_err() {
                        return;
                    }
                }
            }
        });
        Self { heard }
    }

    /// The next message, within a test's patience.
    pub(crate) fn hear(&self) -> ToCompositor {
        self.heard.recv_timeout(PATIENCE).expect("the daemon said nothing to the compositor")
    }

    /// Wait for a key the client typed: the session is alive.
    pub(crate) fn hear_key(&self, key: u32) {
        loop {
            match self.hear() {
                ToCompositor::Input(Input::Key { key: k, .. }) if k == Key(key) => return,
                ToCompositor::Detached => panic!("the session ended, a key {key} was expected"),
                _ => {}
            }
        }
    }

    /// Wait for the client's end.
    pub(crate) fn hear_detached(&self) {
        while self.hear() != ToCompositor::Detached {}
    }
}

/// Startups one at a time: two daemons making the certificate at once could
/// leave the key of one beside the certificate of the other.
pub(crate) static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A daemon of its own with `sound`, its compositor and its door.
pub(crate) struct Daemon {
    pub(crate) addr: SocketAddr,
    pub(crate) door: PathBuf,
    pub(crate) comp: Compositor,
    pub(crate) dir: PathBuf,
}

impl Daemon {
    pub(crate) async fn start(name: &str, sound: Source) -> Self {
        setup();
        let dir = dir(name);
        let (feed, door) = (dir.join("nova").join("remote.sock"), dir.join("nova").join("remoted.sock"));
        let comp = Compositor::listen(&feed);
        let opts = nova_remoted::Options { port: Some(0), bind: "127.0.0.1".parse().unwrap(), feed, door: door.clone(), sound };
        let gate = START.lock().await;
        let (port_tx, port_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(nova_remoted::serve(opts, move |port| {
            let _ = port_tx.send(port);
        }));
        let port = tokio::time::timeout(PATIENCE, port_rx).await.expect("the daemon did not listen").unwrap();
        drop(gate);
        Self { addr: format!("127.0.0.1:{port}").parse().unwrap(), door, comp, dir }
    }

    pub(crate) async fn attach(&self) -> Attach {
        let door = self.door.clone();
        tokio::task::spawn_blocking(move || {
            let mut stream = UnixStream::connect(&door).unwrap();
            stream.write_all(b"attach\n").unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            serde_json::from_str::<Attach>(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
        })
        .await
        .unwrap()
    }

    /// A client with a fresh token that names `hears`; its ticket.
    pub(crate) async fn connect(&self, host: &str, hears: Vec<Lenient<audio::Format>>) -> (Session, String) {
        let attach = self.attach().await;
        let me = Peer { host: host.into(), hears, ..Peer::default() };
        let hello = Hello::new(Auth::Token(attach.token), me, vec![screen()]);
        let (answer, client) = Client::connect(self.addr, &attach.fingerprint, &hello).await.unwrap();
        let ticket = match answer {
            Answer::Welcome(w) => w.ticket,
            other => panic!("{other:?}"),
        };
        let heard = tokio::task::block_in_place(|| self.comp.hear());
        assert!(matches!(heard, ToCompositor::Attached { .. }), "{heard:?}");
        (Session::watch(client), ticket)
    }

    /// Another client that takes the session over with `ticket`.
    pub(crate) async fn take_over(&self, host: &str, ticket: String, hears: Vec<Lenient<audio::Format>>) -> Session {
        let attach = self.attach().await;
        let me = Peer { host: host.into(), hears, ..Peer::default() };
        let hello = Hello::new(Auth::Ticket(ticket), me, vec![screen()]);
        let (answer, client) = Client::connect(self.addr, &attach.fingerprint, &hello).await.unwrap();
        assert!(matches!(answer, Answer::Welcome(_)), "{answer:?}");
        Session::watch(client)
    }

    /// The compositor, from async code.
    pub(crate) fn hear_key(&self, key: u32) {
        tokio::task::block_in_place(|| self.comp.hear_key(key));
    }

    pub(crate) fn hear_detached(&self) {
        tokio::task::block_in_place(|| self.comp.hear_detached());
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn screen() -> Screen {
    Screen { id: "mac".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true }
}

pub(crate) fn pcm() -> Vec<Lenient<audio::Format>> {
    vec![Lenient::Known(PCM)]
}

/// A connected client and a task that accepts every stream the server opens
/// until the connection ends, keeping the ones the test does not read open
/// and remembering every channel.
pub(crate) struct Session {
    pub(crate) client: Client,
    pub(crate) audio: tokio::sync::mpsc::UnboundedReceiver<Receiver>,
    pub(crate) channels: tokio::task::JoinHandle<Vec<Channel>>,
}

impl Session {
    pub(crate) fn watch(client: Client) -> Self {
        let conn = client.conn.clone();
        let (audio_tx, audio) = tokio::sync::mpsc::unbounded_channel();
        let channels = tokio::spawn(async move {
            let (mut seen, mut kept) = (Vec::new(), Vec::<Incoming>::new());
            while let Ok(incoming) = nova_remote_link::stream::accept(&conn).await {
                seen.push(incoming.channel);
                if incoming.channel == Channel::Audio {
                    assert!(incoming.send.is_none(), "Audio is a one-way stream");
                    let _ = audio_tx.send(incoming.recv);
                } else {
                    kept.push(incoming);
                }
            }
            seen
        });
        Self { client, audio, channels }
    }

    /// The `Audio` stream, when the server opens it.
    pub(crate) async fn audio(&mut self) -> Receiver {
        tokio::time::timeout(PATIENCE, self.audio.recv()).await.expect("no Audio stream came").expect("the connection ended with no Audio stream")
    }

    pub(crate) async fn type_key(&self, key: u32) {
        let mut keys = self.client.input().await.unwrap();
        keys.send(&Input::Key { key: Key(key), pressed: true, time: 1 }).await.unwrap();
    }

    /// Leave with a Bye; every channel the server opened over the whole
    /// connection.
    pub(crate) async fn bye(self) -> Vec<Channel> {
        let Session { mut client, channels, .. } = self;
        client.control.0.send(&ClientControl::Bye).await.unwrap();
        let answer = tokio::time::timeout(PATIENCE, client.control.1.next::<ServerControl>()).await.expect("no answer to a bye").unwrap();
        assert_eq!(answer, Some(ServerControl::Bye(Leave::SessionEnded)));
        // The server closes the connection after its goodbye.
        tokio::time::timeout(PATIENCE, channels).await.expect("the server kept the connection after a bye").unwrap()
    }
}

/// The next chunk on `audio`, within the test's patience.
pub(crate) async fn chunk(audio: &mut Receiver) -> Option<(u64, audio::Format, Vec<u8>)> {
    let msg = tokio::time::timeout(PATIENCE, audio.next::<audio::ToClient>()).await.expect("no chunk came").unwrap();
    msg.map(|audio::ToClient::Chunk { seq, format, data }| (seq, format, data))
}

/// Poll `what` until it holds or the deadline passes. Only the deadline is
/// time: nothing in the order of events rests on the pauses.
pub(crate) async fn eventually(within: Duration, what: &str, mut holds: impl FnMut() -> bool) {
    let until = Instant::now() + within;
    while !holds() {
        assert!(Instant::now() < until, "{what}: not within {within:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ------------------------------------------------------------ the source

/// The byte at offset `k` from the start of a capture.
pub(crate) fn pattern_byte(k: usize) -> u8 {
    (k % 251) as u8
}

/// What chunk `seq` must hold: its bytes follow from its number alone, so a
/// chunk dropped before it changes nothing.
pub(crate) fn pattern(seq: u64) -> Vec<u8> {
    pattern_of(seq, CHUNK)
}

/// The same for chunks of `chunk` bytes.
pub(crate) fn pattern_of(seq: u64, chunk: usize) -> Vec<u8> {
    let start = seq as usize * chunk;
    (start..start + chunk).map(pattern_byte).collect()
}

/// A fake source the test feeds: each start of a capture opens a new pipe,
/// and the test writes the pattern into the latest one, in pieces that are
/// not whole chunks.
#[derive(Clone)]
pub(crate) struct Tap {
    pub(crate) pipe: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>,
    /// Bytes of the pattern fed into the latest pipe.
    pub(crate) fed: Arc<AtomicUsize>,
    pub(crate) opened: Arc<AtomicUsize>,
    /// The bytes of one chunk of the format the server is expected to pick.
    pub(crate) chunk: usize,
}

pub(crate) struct Pipe {
    pub(crate) rx: mpsc::Receiver<Vec<u8>>,
    pub(crate) buf: Vec<u8>,
    pub(crate) at: usize,
}

impl Read for Pipe {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at == self.buf.len() {
            match self.rx.recv() {
                Ok(bytes) => (self.buf, self.at) = (bytes, 0),
                // The test dropped its end: the source is over.
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Pieces the pattern is fed in: across chunk borders, never whole chunks.
pub(crate) const PIECES: [usize; 5] = [1000, 5000, 1520, 7, 2153];

impl Tap {
    pub(crate) fn new() -> (Self, Fake) {
        Self::with_chunk(CHUNK)
    }

    /// A tap whose `feed_through` counts chunks of `chunk` bytes.
    pub(crate) fn with_chunk(chunk: usize) -> (Self, Fake) {
        let tap = Self { pipe: Arc::new(Mutex::new(None)), fed: Arc::new(AtomicUsize::new(0)), opened: Arc::new(AtomicUsize::new(0)), chunk };
        let t = tap.clone();
        let fake = Fake::new(move || -> Box<dyn Read + Send> {
            let (tx, rx) = mpsc::channel();
            *t.pipe.lock().unwrap() = Some(tx);
            t.fed.store(0, Ordering::SeqCst);
            t.opened.fetch_add(1, Ordering::SeqCst);
            Box::new(Pipe { rx, buf: Vec::new(), at: 0 })
        });
        (tap, fake)
    }

    /// Feed the pattern in uneven pieces until chunk `seq` is whole. False
    /// if the source is closed (its reader went away).
    pub(crate) fn feed_through(&self, seq: u64) -> bool {
        let pipe = self.pipe.lock().unwrap();
        let Some(tx) = pipe.as_ref() else { panic!("the fake source was never started") };
        let want = (seq as usize + 1) * self.chunk;
        let mut i = 0;
        while self.fed.load(Ordering::SeqCst) < want {
            let from = self.fed.load(Ordering::SeqCst);
            let n = PIECES[i % PIECES.len()].min(want - from).max(1);
            if tx.send((from..from + n).map(pattern_byte).collect()).is_err() {
                return false;
            }
            self.fed.store(from + n, Ordering::SeqCst);
            i += 1;
        }
        true
    }

    /// The pattern ends: the latest pipe is closed.
    pub(crate) fn end(&self) {
        self.pipe.lock().unwrap().take();
    }
}

/// Chunk number `seq` arrived as it should: whole, in `PCM`, the pattern.
pub(crate) fn check(seq: u64, format: audio::Format, data: &[u8]) {
    assert_eq!(format, PCM, "chunk {seq}");
    assert_eq!(data.len(), CHUNK, "chunk {seq} is 20 ms");
    assert!(data == pattern(seq).as_slice(), "chunk {seq} is not the pattern's chunk {seq}");
}
