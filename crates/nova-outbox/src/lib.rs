// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Data a NovaOS process hands other programs through pipes — what it put
//! on the clipboard, files or a screenshot dragged out — written by one
//! thread per process, started with the first transfer, that sleeps while
//! there is nothing to write. Every pipe is written without blocking, so a
//! program that never reads holds up no other transfer and is given up
//! after [`STALL`]; a thread per transfer piled up behind such programs,
//! each holding its copy of the data, and the compositor panicked once the
//! system had no thread left to give. The compositor and every app on
//! `nova-app` use it; it knows nothing of Wayland, only file descriptors.

use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        mpsc::{self, Receiver, Sender, TryRecvError},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

/// A reader that takes nothing for this long is given up: its pipe closes.
const STALL: Duration = Duration::from_secs(10);
/// Transfers under way at most; past them a new one is refused (its pipe
/// closes, the reader gets nothing).
const MAX_UNDER_WAY: usize = 64;

/// The bytes for one pipe.
pub type Bytes = Box<dyn AsRef<[u8]> + Send>;

struct Job {
    fd: OwnedFd,
    make: Box<dyn FnOnce() -> io::Result<Bytes> + Send>,
    what: &'static str,
}

struct Writer {
    jobs: Sender<Job>,
    /// One byte here wakes the thread from `poll` for a new job.
    wake: UnixStream,
}

fn writer() -> Option<&'static Mutex<Writer>> {
    static WRITER: OnceLock<Option<Mutex<Writer>>> = OnceLock::new();
    WRITER
        .get_or_init(|| match start(STALL) {
            Ok((writer, _)) => Some(Mutex::new(writer)),
            Err(err) => {
                tracing::warn!(%err, "no pipe writer: copies and drags reach no other program");
                None
            }
        })
        .as_ref()
}

fn start(stall: Duration) -> io::Result<(Writer, std::thread::JoinHandle<()>)> {
    let (wake, woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    woken.set_nonblocking(true)?;
    let (jobs, queue) = mpsc::channel();
    let thread = nova_panic::spawn("nova-outbox", move || run(&queue, woken, stall))?;
    Ok((Writer { jobs, wake }, thread))
}

/// Write what `make` gives into `fd`, soon and off this thread. `make` runs
/// on the writer's thread, so it may read a file; `what` names the transfer
/// in a warning.
pub fn send(fd: OwnedFd, what: &'static str, make: impl FnOnce() -> io::Result<Bytes> + Send + 'static) {
    let Some(writer) = writer() else { return };
    writer.lock().unwrap_or_else(|e| e.into_inner()).send(Job { fd, make: Box::new(make), what });
}

impl Writer {
    fn send(&self, job: Job) {
        if self.jobs.send(job).is_ok() {
            // A full socket has a byte waiting already: enough to wake it.
            let _ = (&self.wake).write(&[1]);
        }
    }
}

/// One pipe being written.
struct Transfer {
    file: File,
    bytes: Bytes,
    written: usize,
    what: &'static str,
    /// When the reader last took something (or the transfer began).
    moved: Instant,
}

impl Transfer {
    /// Writes what the pipe takes now; false once all is written or the
    /// reader is gone.
    fn write(&mut self) -> bool {
        let bytes: &[u8] = (*self.bytes).as_ref();
        while self.written < bytes.len() {
            match self.file.write(&bytes[self.written..]) {
                Ok(0) => return false,
                Ok(n) => {
                    self.written += n;
                    self.moved = Instant::now();
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // EPIPE: the reader closed its end.
                Err(_) => return false,
            }
        }
        false
    }
}

fn begin(job: Job, under_way: &mut Vec<Transfer>) {
    let Job { fd, make, what } = job;
    if under_way.len() >= MAX_UNDER_WAY {
        tracing::warn!(what, "too many transfers under way: one refused");
        return;
    }
    if let Err(err) = nonblocking(&fd) {
        tracing::warn!(%err, what, "cannot write the pipe without blocking: refused");
        return;
    }
    match make() {
        Ok(bytes) => {
            let mut transfer = Transfer { file: File::from(fd), bytes, written: 0, what, moved: Instant::now() };
            // Only a transfer that needs another writable event takes an active slot.
            if transfer.write() {
                under_way.push(transfer);
            }
        }
        Err(err) => tracing::warn!(%err, what, "nothing to send"),
    }
}

fn nonblocking(fd: &OwnedFd) -> io::Result<()> {
    let fd = fd.as_raw_fd();
    // SAFETY: fcntl on a descriptor the caller owns, for its flags only.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The writer's thread: until every sender is gone and nothing is left to
/// write, it takes jobs, writes what the pipes take and sleeps in `poll`
/// until one takes more, a job comes or a reader stalls.
fn run(queue: &Receiver<Job>, mut woken: UnixStream, stall: Duration) {
    let mut under_way: Vec<Transfer> = Vec::new();
    let mut senders = true;
    loop {
        loop {
            match queue.try_recv() {
                Ok(job) => begin(job, &mut under_way),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    senders = false;
                    break;
                }
            }
        }
        under_way.retain_mut(Transfer::write);
        let now = Instant::now();
        under_way.retain(|t| {
            let alive = now.duration_since(t.moved) < stall;
            if !alive {
                tracing::warn!(what = t.what, written = t.written, stall_s = stall.as_secs(), "the reader took nothing for the stall time: given up, its pipe closes");
            }
            alive
        });
        if !senders && under_way.is_empty() {
            return;
        }
        let mut fds: Vec<libc::pollfd> = Vec::with_capacity(under_way.len() + 1);
        if senders {
            fds.push(libc::pollfd { fd: woken.as_raw_fd(), events: libc::POLLIN, revents: 0 });
        }
        fds.extend(under_way.iter().map(|t| libc::pollfd { fd: t.file.as_raw_fd(), events: libc::POLLOUT, revents: 0 }));
        let first_stall = under_way.iter().map(|t| (t.moved + stall).saturating_duration_since(now)).min();
        let timeout = first_stall.map_or(-1, |d| i32::try_from(d.as_millis() + 1).unwrap_or(i32::MAX));
        // SAFETY: `fds` is a live array of `fds.len()` pollfds.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                tracing::warn!(%err, "pipe writer: poll failed");
                return;
            }
        }
        if senders {
            let mut drained = [0u8; 64];
            loop {
                match woken.read(&mut drained) {
                    Ok(0) => {
                        // Every waker is gone: the queue will say so too.
                        senders = false;
                        break;
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: usize = 4 << 20;

    fn pipe() -> (File, OwnedFd) {
        let (r, w) = UnixStream::pair().unwrap();
        (File::from(OwnedFd::from(r)), OwnedFd::from(w))
    }

    fn bytes(n: usize) -> impl FnOnce() -> io::Result<Bytes> + Send + 'static {
        move || Ok(Box::new(vec![7u8; n]) as Bytes)
    }

    #[test]
    fn a_reader_that_never_reads_holds_up_no_other() {
        let (writer, thread) = start(Duration::from_secs(30)).unwrap();
        let (_stalled, fd) = pipe();
        writer.send(Job { fd, make: Box::new(bytes(BIG)), what: "stalled" });
        let (mut reader, fd) = pipe();
        writer.send(Job { fd, make: Box::new(bytes(BIG)), what: "read" });
        let mut got = Vec::new();
        reader.read_to_end(&mut got).unwrap();
        assert_eq!(got.len(), BIG, "the second reader got everything while the first took nothing");
        drop(writer);
        drop(_stalled);
        thread.join().unwrap();
    }

    #[test]
    fn a_stalled_reader_is_given_up() {
        let (writer, thread) = start(Duration::from_millis(200)).unwrap();
        let (mut reader, fd) = pipe();
        writer.send(Job { fd, make: Box::new(bytes(BIG)), what: "slow" });
        std::thread::sleep(Duration::from_millis(600));
        let mut got = Vec::new();
        reader.read_to_end(&mut got).unwrap();
        assert!(got.len() < BIG, "the pipe closed before the end: {} bytes", got.len());
        drop(writer);
        thread.join().unwrap();
    }

    #[test]
    fn a_burst_of_short_transfers_does_not_fill_the_active_slots() {
        let mut under_way = Vec::new();
        let mut readers = Vec::new();
        for _ in 0..=MAX_UNDER_WAY {
            let (reader, fd) = pipe();
            readers.push(reader);
            begin(Job { fd, make: Box::new(bytes(1)), what: "short" }, &mut under_way);
        }
        under_way.retain_mut(Transfer::write);
        for mut reader in readers {
            let mut got = Vec::new();
            reader.read_to_end(&mut got).unwrap();
            assert_eq!(got, [7]);
        }
    }

    #[test]
    fn nothing_to_send_closes_the_pipe() {
        let (writer, thread) = start(Duration::from_secs(30)).unwrap();
        let (mut reader, fd) = pipe();
        writer.send(Job { fd, make: Box::new(|| Err(io::Error::other("gone"))), what: "missing" });
        let mut got = Vec::new();
        reader.read_to_end(&mut got).unwrap();
        assert!(got.is_empty());
        drop(writer);
        thread.join().unwrap();
    }
}
