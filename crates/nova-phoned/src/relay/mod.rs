// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The opaque relay (`nova-phoned --relay`, `docs/phone/b2-relay.md`): each
//! TCP connection from 127.0.0.1 or the user's own networks ([`scope`]) becomes a new connection through the owner's
//! door, and its bytes are copied both ways untouched — never parsed, never
//! logged. The relay holds no key, home, bus or socket path: only its listener
//! and the door. Limits come from [`admission`]; the door closing or failing
//! ends every connection and the process.
//!
//! Threads: the accept loop, which never waits on the owner; a door writer fed
//! by a bounded queue; one reader of the door's events; a reaper that sleeps
//! until the earliest handshake deadline or a finished connection (otherwise
//! until woken); two copy threads per connection. Nothing ticks while idle.
//!
//! Lifecycle of a connection: room is checked before anything is made for it;
//! then both ends exist (so a cut can always close it), it is queued for the
//! door and carried ([`pump`] says how each direction ends). Its total permit is
//! released by the reaper only after both copy threads were joined, and its
//! descriptors close with that release: per permit at most two threads and two
//! descriptors. Owner ends not yet handed (queued, in the writer's hands, just
//! made) are counted apart and never exceed the pending limit, even when their
//! connection was cut and released while they waited.

pub(crate) mod admission;
mod config;
pub(crate) mod door;
mod pump;
use nova_phone::scope;

use std::{
    io,
    net::{Shutdown, TcpListener, TcpStream},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc, Condvar, Mutex, MutexGuard,
    },
    thread::JoinHandle,
    time::Instant,
};

use admission::{Admit, Id, Limits, Table};
use door::{Door, Event, Events};

pub(crate) fn run(args: &[String]) -> io::Result<()> {
    let config = config::Config::parse(args)?;
    config::only_declared(&config.declared())?;
    let door = config::owner_door(config.owner)?;
    let listener = config::listener(&config.listen)?;
    let (door, events) = door::ScmDoor::split(door, config.door_limit)?;
    let address = listener.local_addr()?;
    // The only line the relay prints on stdout: where it listens, for its starter — once everything is made (the
    // door's stopper, the threads), so a starter that counts the relay's descriptors from then sees its steady state.
    serve(listener, door, events, config.limits, spawn_thread, Box::new(move || println!("relay {address}")))
}

/// Starts a copy thread; a parameter so a failing start can be tested.
pub(crate) type Spawn = fn(&'static str, Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>;

fn spawn_thread(name: &'static str, f: Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(f)
}

/// The copy threads of one connection, until the reaper joins them.
#[derive(Default)]
struct Life {
    running: u8,
    threads: Vec<JoinHandle<()>>,
    /// Every start was tried and its handle kept: only then can it be released.
    sealed: bool,
}

/// One carried connection: both ends, to cut it from any thread.
struct Conn {
    tcp: TcpStream,
    local: UnixStream,
    life: Mutex<Life>,
}

impl Conn {
    fn cut(&self) {
        let _ = self.tcp.shutdown(Shutdown::Both);
        let _ = self.local.shutdown(Shutdown::Both);
    }

    fn life(&self) -> MutexGuard<'_, Life> {
        self.life.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Handle = Arc<Conn>;

/// What the lock guards: the table, the connections whose threads ended and
/// the owner ends not yet handed.
struct Book {
    table: Table<Handle>,
    done: Vec<Id>,
    /// Owner ends that exist on the relay's side: just made, in the door's
    /// queue or in the writer's hands. Never above the pending limit: an end
    /// outlives its connection when the connection is cut while it waits, so
    /// the table alone does not bound them.
    unhanded: usize,
}

struct Shared {
    book: Mutex<Book>,
    /// Wakes the reaper: a new deadline, a finished connection, or leaving.
    wake: Condvar,
    closing: AtomicBool,
    /// Why the relay left, when it was a failure (the owner stopped reading).
    failure: Mutex<Option<String>>,
    /// Owned here so no thread can ever shut down a reused descriptor number.
    listener: TcpListener,
    stop_door: Box<dyn Fn() + Send + Sync>,
    /// At most this many owner ends on the relay's side (`Book::unhanded`).
    ends: usize,
}

impl Shared {
    fn book(&self) -> MutexGuard<'_, Book> {
        // A copy thread that panicked leaves a consistent table: keep going.
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The door closed or failed: cut every connection, stop the door and
    /// accepting. The first reason wins.
    fn leave(&self, failure: Option<String>) {
        if let Some(why) = failure {
            self.failure.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(why);
        }
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        for conn in self.book().table.cut_all() {
            conn.cut();
        }
        self.wake.notify_all();
        (self.stop_door)();
        // Wakes the blocked `accept` (EINVAL); the listener lives in `Shared`.
        // SAFETY: shutdown on a descriptor this struct owns.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
    }

    /// A copy thread ended, or failed to start: when none runs and every start
    /// was tried, the reaper joins them and releases the permit.
    fn finished(&self, id: Id, conn: &Conn, starts: usize) {
        let ready = {
            let mut life = conn.life();
            life.running -= starts as u8;
            life.running == 0 && life.sealed
        };
        if ready {
            self.book().done.push(id);
            self.wake.notify_all();
        }
    }

    /// An owner end the relay held is closed (handed, or dropped unhanded).
    fn end_closed(&self) {
        self.book().unhanded -= 1;
    }

    fn cut(&self, id: Id, conn: &Conn) {
        self.book().table.cut(id);
        conn.cut();
    }
}

/// Serve until the door closes or fails. Every connection is cut before it
/// returns; `Err` says why when the owner failed.
pub(crate) fn serve(listener: TcpListener, door: impl Door + 'static, events: impl Events + 'static, limits: Limits, spawn: Spawn,
    ready: Box<dyn FnOnce()>) -> io::Result<()> {
    let shared = Arc::new(Shared {
        book: Mutex::new(Book { table: Table::new(limits), done: Vec::new(), unhanded: 0 }),
        wake: Condvar::new(),
        closing: AtomicBool::new(false),
        failure: Mutex::new(None),
        listener,
        stop_door: door.stopper()?,
        ends: limits.unauthenticated,
    });
    // Bounded: an owner that stopped reading makes new connections refused at
    // once instead of queueing without end, until the writer gives up on it.
    // `Book::unhanded` refuses before the queue is full (the writer's end counts
    // too), so `try_send` fails only when the writer is gone.
    let (queue, waiting) = sync_channel(limits.unauthenticated);
    let thread = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f);
    let reader = thread("relay-door-in", { let s = shared.clone(); Box::new(move || read_events(&s, events)) })?;
    let writer = thread("relay-door-out", { let s = shared.clone(); Box::new(move || write_door(&s, door, waiting)) })?;
    let reaper = thread("relay-reaper", { let s = shared.clone(); Box::new(move || reap(&s)) })?;
    ready();
    let incoming = shared.listener.incoming().take_while(|_| !shared.closing.load(Ordering::SeqCst));
    let report = |turn: nova_child::accept::Turn| eprintln!("nova-phoned: accept {turn:?}");
    nova_child::accept::serve(incoming, std::thread::sleep, report, |tcp| carry(&shared, &queue, spawn, tcp));
    shared.leave(None);
    drop(queue);
    let _ = (reaper.join(), writer.join());
    // The door is shut both ways by now, so the reader has returned or is about to.
    let _ = reader.join();
    let failure = shared.failure.lock().unwrap_or_else(|e| e.into_inner()).take();
    failure.map_or(Ok(()), |why| Err(io::Error::other(why)))
}

fn read_events(shared: &Shared, mut events: impl Events) {
    while let Some(event) = events.next() {
        match event {
            Event::Admitted(id) => {
                if let Admit::Late(conn) = shared.book().table.admitted(id, Instant::now()) {
                    conn.cut();
                }
            }
            // A newer owner's record: nothing the relay acts on.
            Event::Unknown(_) => {}
        }
    }
    shared.leave(None);
}

/// Hands queued connections to the owner, one at a time, each with a bounded
/// wait; sleeps on the queue when there is nothing to hand.
fn write_door(shared: &Shared, mut door: impl Door, waiting: Receiver<(Id, UnixStream)>) {
    for (id, end) in waiting {
        if shared.closing.load(Ordering::SeqCst) {
            return;
        }
        // Cut while it waited (deadline): the owner never hears of it.
        if !shared.book().table.live(id) {
            drop(end);
            shared.end_closed();
            continue;
        }
        // `hand` consumes the end: closed on our side when it returns.
        let handed = door.hand(id, end);
        shared.end_closed();
        if let Err(e) = handed {
            shared.leave(Some(format!("owner door: {e}; every connection cut")));
            return;
        }
    }
}

/// Sleeps until the earliest handshake deadline or a finished connection;
/// cuts what is due, joins finished threads and releases their permits.
fn reap(shared: &Shared) {
    let mut book = shared.book();
    loop {
        if shared.closing.load(Ordering::SeqCst) {
            return;
        }
        let done = std::mem::take(&mut book.done);
        if !done.is_empty() {
            let conns: Vec<(Id, Handle)> = done.into_iter().filter_map(|id| book.table.handle(id).map(|c| (id, c))).collect();
            drop(book);
            for (_, conn) in &conns {
                let threads = std::mem::take(&mut conn.life().threads);
                for t in threads {
                    // They have returned or are returning: nothing is left to block on.
                    let _ = t.join();
                }
            }
            book = shared.book();
            for (id, _) in &conns {
                book.table.close(*id);
            }
            // The last references go here: the connection's descriptors close.
            drop(conns);
            continue;
        }
        let now = Instant::now();
        for (_, conn) in book.table.expire(now) {
            conn.cut();
        }
        book = match book.table.next_deadline() {
            None => shared.wake.wait(book).unwrap_or_else(|e| e.into_inner()),
            Some(at) => shared.wake.wait_timeout(book, at.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
        };
    }
}

/// Take one accepted connection: room first (the table's and for one more
/// owner end), then both ends, a place in the door's queue and two copiers.
/// Refused (a foreign peer, full, owner ends at the limit, closing) — it just closes; nothing
/// was made for it.
fn carry(shared: &Arc<Shared>, queue: &SyncSender<(Id, UnixStream)>, spawn: Spawn, tcp: TcpStream) {
    // A peer outside the user's networks is closed before anything is made for it.
    if !tcp.peer_addr().is_ok_and(|p| scope::peer(&p)) {
        return;
    }
    let (id, conn, end) = {
        let mut book = shared.book();
        // Under the lock: `leave` sets `closing` before it takes the lock to cut.
        if shared.closing.load(Ordering::SeqCst) || book.table.room().is_err() || book.unhanded >= shared.ends {
            return;
        }
        let Ok((local, end)) = UnixStream::pair() else { return };
        let _ = tcp.set_nodelay(true);
        let conn = Arc::new(Conn { tcp, local, life: Mutex::new(Life { running: 2, ..Life::default() }) });
        let Ok(id) = book.table.open(Instant::now(), conn.clone()) else { return };
        book.unhanded += 1;
        (id, conn, end)
    };
    shared.wake.notify_all();
    if let Err(refused) = queue.try_send((id, end)) {
        drop(refused);
        let mut book = shared.book();
        book.unhanded -= 1;
        book.table.close(id);
        drop(book);
        return conn.cut();
    }
    let mut threads = Vec::new();
    for inward in [true, false] {
        let (s, c) = (shared.clone(), conn.clone());
        let work = move || {
            if inward {
                // The client's end of stream reaches the owner as a half-close.
                match io::copy(&mut &c.tcp, &mut &c.local) {
                    Ok(_) => drop(c.local.shutdown(Shutdown::Write)),
                    Err(_) => s.cut(id, &c),
                }
            } else {
                // However the owner's side ended, the connection ends with it.
                pump::outward(&c.local, &c.tcp);
                s.cut(id, &c);
            }
            s.finished(id, &c, 1);
        };
        match spawn(if inward { "relay-in" } else { "relay-out" }, Box::new(work)) {
            Ok(t) => threads.push(t),
            Err(_) => {
                shared.cut(id, &conn);
                shared.finished(id, &conn, 1);
            }
        }
    }
    let ready = {
        let mut life = conn.life();
        life.threads = threads;
        life.sealed = true;
        life.running == 0
    };
    if ready {
        shared.book().done.push(id);
        shared.wake.notify_all();
    }
}

#[cfg(test)]
mod peak_tests;
#[cfg(test)]
mod tests;
