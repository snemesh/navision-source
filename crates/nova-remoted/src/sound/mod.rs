// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's sound for a client that hears it: the monitor of the
//! default output through pw-record (or a test's source) in the format
//! [`pick`] takes from the client's `hears`, cut into 20 ms chunks of it on a
//! thread of its own and queued for the client's `Audio`
//! stream. The queue keeps the newest [`QUEUE`] chunks and drops the old
//! ones, so it never piles them up itself; but a network slower than the
//! sound first fills QUIC's send buffer, and there the delay does pile up
//! (`docs/REMOTE.md`, «Звук»).
//!
//! The volume of the server does not apply: the monitor is taken before it
//! (`docs/REMOTE.md`).

use nova_child::Program;
use nova_remote_protocol::{
    audio::{chunk_bytes, Format},
    scene::Lenient,
};
use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};
use tokio::sync::broadcast;

/// Chunks waiting for the network: 80 ms. A power of two, as broadcast
/// rounds its capacity up to one.
pub const QUEUE: usize = 4;

/// The rates pw-record is asked for: PipeWire resamples the monitor to any of them.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// Where the sound comes from.
pub enum Source {
    /// pw-record with [`args`].
    PwRecord,
    /// Any program writing s16 stereo at the picked rate to its stdout.
    Command(Program),
    /// Bytes a test gives.
    Fake(Fake),
}

/// A test's source: `open` gives the bytes of each capture; copies share
/// the counts of starts and stops.
#[derive(Clone)]
pub struct Fake {
    open: Arc<dyn Fn() -> Box<dyn Read + Send> + Send + Sync>,
    started: Arc<AtomicUsize>,
    stopped: Arc<AtomicUsize>,
}

impl Fake {
    pub fn new(open: impl Fn() -> Box<dyn Read + Send> + Send + Sync + 'static) -> Self {
        Self { open: Arc::new(open), started: Arc::default(), stopped: Arc::default() }
    }

    /// Captures started.
    pub fn started(&self) -> usize {
        self.started.load(Ordering::SeqCst)
    }

    /// Captures stopped (dropped).
    pub fn stopped(&self) -> usize {
        self.stopped.load(Ordering::SeqCst)
    }
}

/// pw-record's arguments: stereo s16 at `rate` in 20 ms, the monitor of
/// the default output, to stdout; as nova-recd's, no --media-name
/// (pw-record 1.6 exits on it).
pub fn args(rate: u32) -> Vec<String> {
    let rate = format!("--rate={rate}");
    ["--raw", "--format=s16", "--latency=20ms", &rate, "--channels=2", "-P", "{ stream.capture.sink = true }", "-"].map(String::from).into()
}

/// The first format of a client's `hears` the server can produce: Pcm16
/// stereo at a rate in [`RATES`]. `None`: the client gets no sound.
pub(crate) fn pick(hears: &[Lenient<Format>]) -> Option<Format> {
    hears.iter().filter_map(Lenient::known).copied().find(|format| match *format {
        Format::Pcm16 { rate, channels } => channels == 2 && RATES.contains(&rate),
    })
}

/// Whole chunks of `frame` bytes of what came, `rest` carrying what is
/// short of one.
pub(crate) fn cut(rest: &mut Vec<u8>, bytes: &[u8], frame: usize) -> Vec<Vec<u8>> {
    rest.extend_from_slice(bytes);
    let whole = rest.len() / frame * frame;
    let chunks = rest[..whole].chunks_exact(frame).map(<[u8]>::to_vec).collect();
    rest.drain(..whole);
    chunks
}

/// One chunk of the capture, numbered from its start.
#[derive(Clone, Debug)]
pub(crate) struct Chunk {
    pub seq: u64,
    pub data: Vec<u8>,
}

type Shared = Arc<Mutex<Option<Child>>>;

fn lock(child: &Shared) -> MutexGuard<'_, Option<Child>> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A running capture. Its reader thread owns the process: it waits for it
/// and logs how it ended; dropping the capture only kills it.
pub(crate) struct Capture {
    child: Option<Shared>,
    stopping: Arc<AtomicBool>,
    /// A fake's count of stops.
    stopped: Option<Arc<AtomicUsize>>,
}

impl Capture {
    /// Start capturing in `format` (from [`pick`]); its chunks come on the
    /// receiver. `None` (logged) if the source does not start. On a thread
    /// that lives as long as the daemon: a command dies with the thread that
    /// started it.
    pub(crate) fn start(source: &Source, format: Format) -> Option<(Self, broadcast::Receiver<Chunk>)> {
        let stopping = Arc::new(AtomicBool::new(false));
        let (tx, rx) = broadcast::channel(QUEUE);
        let frame = chunk_bytes(format);
        let Format::Pcm16 { rate, .. } = format;
        let pw_record;
        let program = match source {
            Source::Fake(fake) => {
                let bytes = (fake.open)();
                fake.started.fetch_add(1, Ordering::SeqCst);
                let capture = Self { child: None, stopping: stopping.clone(), stopped: Some(fake.stopped.clone()) };
                if let Err(err) = spawn(bytes, frame, tx, None, stopping, "fake".into()) {
                    tracing::warn!(%err, "remote: no thread for the sound");
                    return None;
                }
                tracing::info!(source = "fake", ?format, "remote: sound capture started");
                return Some((capture, rx));
            }
            Source::PwRecord => {
                pw_record = Program { path: "pw-record".into(), args: args(rate).into_iter().map(Into::into).collect() };
                &pw_record
            }
            Source::Command(program) => program,
        };
        let what = program.path.display().to_string();
        let mut command = Command::new(&program.path);
        // Its complaints go where the daemon's log goes.
        command.args(&program.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        nova_child::bind_to_parent(&mut command, libc::SIGKILL);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                tracing::warn!(program = %what, %err, "remote: the sound capture did not start");
                return None;
            }
        };
        let pid = child.id();
        let Some(out) = child.stdout.take() else {
            tracing::warn!(program = %what, "remote: the sound capture has no output");
            end(&what, child, true);
            return None;
        };
        let shared = Arc::new(Mutex::new(Some(child)));
        // Before the reader starts: a process that exits at once has it log its end.
        tracing::info!(program = %what, pid, ?format, "remote: sound capture started");
        if let Err(err) = spawn(Box::new(out), frame, tx, Some(shared.clone()), stopping.clone(), what.clone()) {
            tracing::warn!(program = %what, %err, "remote: no thread for the sound");
            if let Some(child) = lock(&shared).take() {
                end(&what, child, true);
            }
            return None;
        }
        Some((Self { child: Some(shared), stopping, stopped: None }, rx))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(child) = &self.child {
            // The reader sees the pipe end, waits for the process and logs.
            if let Some(child) = lock(child).as_mut() {
                if let Err(err) = child.kill() {
                    tracing::warn!(pid = child.id(), %err, "remote: cannot stop the sound capture");
                }
            }
        }
        if let Some(stopped) = &self.stopped {
            stopped.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn spawn(
    bytes: Box<dyn Read + Send>,
    frame: usize,
    tx: broadcast::Sender<Chunk>,
    child: Option<Shared>,
    stopping: Arc<AtomicBool>,
    what: String,
) -> io::Result<()> {
    std::thread::Builder::new().name("remote-sound".into()).spawn(move || pump(bytes, frame, tx, child, stopping, &what)).map(drop)
}

/// Kill (if `kill`) and wait for a capture's process; its status.
fn end(what: &str, mut child: Child, kill: bool) -> Option<std::process::ExitStatus> {
    if kill {
        if let Err(err) = child.kill() {
            tracing::warn!(program = %what, %err, "remote: cannot stop the sound capture");
        }
    }
    match child.wait() {
        Ok(status) => Some(status),
        Err(err) => {
            tracing::warn!(program = %what, %err, "remote: cannot collect the sound capture");
            None
        }
    }
}

/// The reader: cut the bytes into chunks of `frame` bytes and queue them until the source
/// ends or nobody listens; then collect the process.
fn pump(mut bytes: Box<dyn Read + Send>, frame: usize, tx: broadcast::Sender<Chunk>, child: Option<Shared>, stopping: Arc<AtomicBool>, what: &str) {
    let (mut rest, mut buf, mut seq) = (Vec::with_capacity(frame), vec![0u8; 16 << 10], 0u64);
    let mut failed = None;
    let unheard = 'read: loop {
        let n = match bytes.read(&mut buf) {
            Ok(0) => break false,
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                failed = Some(err);
                break false;
            }
        };
        for data in cut(&mut rest, &buf[..n], frame) {
            if tx.send(Chunk { seq, data }).is_err() {
                break 'read true;
            }
            seq += 1;
        }
    };
    drop(bytes);
    // A process nobody listens to is killed: it could block on a full pipe.
    let status = child.and_then(|c| lock(&c).take()).and_then(|c| end(what, c, unheard));
    let status = status.map(|s| s.to_string());
    if stopping.load(Ordering::SeqCst) || unheard {
        tracing::info!(program = %what, chunks = seq, ?status, "remote: sound capture stopped");
    } else {
        let err = failed.map(|e| e.to_string());
        tracing::warn!(program = %what, chunks = seq, ?status, ?err, "remote: the sound capture ended by itself");
    }
}

#[cfg(test)]
mod tests;
