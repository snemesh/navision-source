// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A [`Link`] on a thread of its own, for a client whose event loop cannot
//! watch a pipe (a `nova-app` window has only a waker): orders go in through
//! a channel, what the service says comes out through another, and the
//! waker is called whenever there is something to take.
//!
//! The thread sleeps in `poll(2)` on the service's pipe and a wake-up
//! socket; its only timeouts are the deadline of an unacknowledged request
//! and the moment an idle service is let go ([`LINGER`]). With nothing
//! asked of it, nothing wakes it. Dropping the [`Remote`] ends the thread,
//! and the service with it.
//!
//! What the thread hears waits in a channel until the client takes it, and
//! the client may order a new session or key job before it does. So every
//! event of a session or a key job crosses with the number of the order it
//! belongs to ([`Run`]), and [`Remote::heard`] gives only those of the
//! latest: words and `Exited` an earlier session left untaken are not the
//! new one's (#1549, the mistake [`Link::start`] had inside one thread).

use crate::link::{Link, Watch};
use crate::wire::{Event, KeyJob, KeyOf, SessionOptions, Voice};
use nova_child::Program;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long the service may run with nothing to do before it is let go:
/// the services' rule (`CLAUDE.md`, ~10 s), long enough to keep one
/// running between the phrases of a conversation.
pub const LINGER: Duration = Duration::from_secs(10);

/// What the client asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Start(SessionOptions),
    Stop,
    Cancel,
    KeyJob(KeyJob, KeyOf),
    /// Read `text` aloud; its events come as [`Heard::Speech`] with `ticket`.
    Speak { ticket: u64, text: String, voice: Voice },
    /// Silence speech `ticket` (or drop it from the queue).
    Hush(u64),
}

/// What the service said.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// An event of the session.
    Session(Event),
    /// An event of the key job: its error is not the session's.
    Key(Event),
    /// An event of the speech with this ticket.
    Speech(u64, Event),
}

/// Which session and which key job are the latest: each order that begins
/// or drops one counts, on the client's side when it is sent and on the
/// thread's when it is applied, so an event knows the order it came after.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Run {
    session: u64,
    job: u64,
}

impl Run {
    fn ordered(&mut self, order: &Order) {
        match order {
            Order::Start(_) | Order::Cancel => self.session += 1,
            Order::KeyJob(..) => self.job += 1,
            Order::Stop | Order::Speak { .. } | Order::Hush(_) => {}
        }
    }
}

/// What crosses from the thread: an event with the order it belongs to.
enum Told {
    Session(u64, Event),
    Key(u64, Event),
    Speech(u64, Event),
}

/// The client's handle; the link itself lives on the thread.
pub struct Remote {
    orders: mpsc::Sender<Order>,
    heard: mpsc::Receiver<Told>,
    bell: UnixStream,
    next_ticket: u64,
    /// The latest session and key job ordered.
    run: Cell<Run>,
}

impl Remote {
    /// Starts the thread; the service itself starts with the first order.
    /// `wake` is called (from that thread) when [`Remote::heard`] has news.
    pub fn new(program: Program, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Self::with_linger(program, LINGER, wake)
    }

    /// The same, letting an idle service go after `linger` (tests).
    pub fn with_linger(program: Program, linger: Duration, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (orders, inbox) = mpsc::channel();
        let (outbox, heard) = mpsc::channel();
        let (bell, ear) = UnixStream::pair()?;
        ear.set_nonblocking(true)?;
        std::thread::Builder::new().name("nova-voice-link".into()).spawn(move || serve(program, linger, &inbox, &outbox, &ear, &wake))?;
        Ok(Self { orders, heard, bell, next_ticket: 1, run: Cell::default() })
    }

    pub fn send(&self, order: Order) {
        let mut run = self.run.get();
        run.ordered(&order);
        self.run.set(run);
        if self.orders.send(order).is_ok() {
            // A full socket already holds a wake-up; nothing is lost.
            let _ = (&self.bell).write(&[1]);
        }
    }

    /// Queues `text` to be read aloud; its events carry the ticket returned.
    pub fn speak(&mut self, text: String, voice: Voice) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.send(Order::Speak { ticket, text, voice });
        ticket
    }

    /// What the service said since the last call, of the latest session and
    /// key job ordered only. Never waits.
    pub fn heard(&self) -> Vec<Heard> {
        let run = self.run.get();
        let latest = |told| match told {
            Told::Session(n, event) => (n == run.session).then_some(Heard::Session(event)),
            Told::Key(n, event) => (n == run.job).then_some(Heard::Key(event)),
            Told::Speech(ticket, event) => Some(Heard::Speech(ticket, event)),
        };
        self.heard.try_iter().filter_map(latest).collect()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        // The orders channel closes with `self`; the bell makes the thread look.
        let _ = (&self.bell).write(&[0]);
    }
}

/// The thread: orders in, events out, until the client is gone.
fn serve(program: Program, linger: Duration, inbox: &mpsc::Receiver<Order>, outbox: &mpsc::Sender<Told>, ear: &UnixStream, wake: &dyn Fn()) {
    let pipes: Rc<RefCell<Vec<Watch>>> = Rc::default();
    let watched = pipes.clone();
    let mut link = Link::new(program, move |w| {
        watched.borrow_mut().push(w);
        true
    });
    // Tickets of the client by the link's ids, and back.
    let mut tickets: HashMap<u64, u64> = HashMap::new();
    let mut ids: HashMap<u64, u64> = HashMap::new();
    let mut idle_since: Option<Instant> = None;
    let mut run = Run::default();
    loop {
        loop {
            match inbox.try_recv() {
                Ok(order) => {
                    run.ordered(&order);
                    apply(&mut link, order, &mut tickets, &mut ids);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        let mut news = false;
        for (of_session, event) in link.events_apart() {
            let told = if of_session { Told::Session(run.session, event) } else { Told::Key(run.job, event) };
            news |= outbox.send(told).is_ok();
        }
        for (id, event) in link.speech_events() {
            let Some(&ticket) = tickets.get(&id) else { continue };
            if matches!(event, Event::Spoken | Event::Failed(_) | Event::Cut) {
                tickets.remove(&id);
                ids.remove(&ticket);
            }
            news |= outbox.send(Told::Speech(ticket, event)).is_ok();
        }
        if news {
            wake();
        }
        let now = Instant::now();
        idle_since = if link.idle() { Some(idle_since.unwrap_or(now)) } else { None };
        if idle_since.is_some_and(|at| now >= at + linger) {
            link.release();
            pipes.borrow_mut().clear();
            idle_since = None;
        }
        let deadline = [link.ack_deadline(), idle_since.map(|at| at + linger)].into_iter().flatten().min();
        let ready = wait(ear, &pipes.borrow(), deadline);
        if ready.0 {
            let mut drain = [0u8; 64];
            while matches!((&*ear).read(&mut drain), Ok(n) if n > 0) {}
        }
        if ready.1 {
            pipes.borrow_mut().retain(|w| link.readable(w.generation, &w.lines));
        }
        link.tick(Instant::now());
    }
}

fn apply(link: &mut Link, order: Order, tickets: &mut HashMap<u64, u64>, ids: &mut HashMap<u64, u64>) {
    match order {
        Order::Start(options) => link.start(options),
        Order::Stop => link.stop(),
        Order::Cancel => link.cancel(),
        Order::KeyJob(job, of) => link.key_job_of(job, of),
        Order::Speak { ticket, text, voice } => {
            let id = link.speak(text, voice);
            tickets.insert(id, ticket);
            ids.insert(ticket, id);
        }
        Order::Hush(ticket) => {
            if let Some(id) = ids.remove(&ticket) {
                tickets.remove(&id);
                link.hush(id);
            }
        }
    }
}

/// Sleeps until the bell rings, a pipe is readable or `deadline` passes:
/// (bell rang, some pipe is readable or closed).
fn wait(ear: &UnixStream, pipes: &[Watch], deadline: Option<Instant>) -> (bool, bool) {
    let mut fds: Vec<libc::pollfd> = std::iter::once(ear.as_raw_fd())
        .chain(pipes.iter().map(|w| w.lines.as_raw_fd()))
        .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 })
        .collect();
    let timeout = deadline.map_or(-1, |at| {
        let left = at.saturating_duration_since(Instant::now());
        // Rounded up: waking a hair early would only loop once more.
        i32::try_from(left.as_millis() + 1).unwrap_or(i32::MAX)
    });
    // SAFETY: `fds` is a live array of `fds.len()` pollfd structures.
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
    if n <= 0 {
        return (false, false);
    }
    (fds[0].revents != 0, fds[1..].iter().any(|f| f.revents != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const HELLO: &str = r#"printf '{"kind":"hello","protocol":11}\n'"#;

    fn sh(script: &str) -> Program {
        Program { path: "sh".into(), args: vec!["-c".into(), script.into()] }
    }

    /// Takes what the remote hears until `done` holds, sleeping on the waker.
    fn until(remote: &Remote, rang: &Arc<(std::sync::Mutex<usize>, std::sync::Condvar)>, done: impl Fn(&[Heard]) -> bool) -> Vec<Heard> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        loop {
            got.extend(remote.heard());
            if done(&got) {
                return got;
            }
            let (lock, bell) = &**rang;
            let count = lock.lock().unwrap();
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out with {got:?}");
            let _ = bell.wait_timeout(count, left.min(Duration::from_millis(50))).unwrap();
        }
    }

    fn ringer() -> (Arc<(std::sync::Mutex<usize>, std::sync::Condvar)>, impl Fn() + Send + 'static) {
        let rang = Arc::new((std::sync::Mutex::new(0), std::sync::Condvar::new()));
        let r = rang.clone();
        (rang, move || {
            *r.0.lock().unwrap() += 1;
            r.1.notify_all();
        })
    }

    /// Waits until the waker rang: what the service said is in the channel, untaken.
    fn rung(rang: &Arc<(std::sync::Mutex<usize>, std::sync::Condvar)>) {
        let (lock, bell) = &**rang;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut count = lock.lock().unwrap();
        while *count == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the service said nothing");
            count = bell.wait_timeout(count, left).unwrap().0;
        }
    }

    #[test]
    fn speech_and_sessions_come_back_through_the_waker() {
        let script = format!(
            r#"{HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"speaking"}}\n{{"kind":"event","id":1,"event":"spoken"}}\n'; read -r b; printf '{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":{{"utterance":"привет"}}}}\n'; exec sleep 5"#
        );
        let (rang, wake) = ringer();
        let mut remote = Remote::new(sh(&script), wake).unwrap();
        let ticket = remote.speak("Раз.".into(), Voice::default());
        let got = until(&remote, &rang, |h| h.contains(&Heard::Speech(ticket, Event::Spoken)));
        assert_eq!(got, [Heard::Speech(ticket, Event::Speaking), Heard::Speech(ticket, Event::Spoken)]);
        remote.send(Order::Start(SessionOptions { utterances: true, ..Default::default() }));
        let got = until(&remote, &rang, |h| !h.is_empty());
        assert_eq!(got, [Heard::Session(Event::Utterance("привет".into()))]);
    }

    #[test]
    fn a_missing_service_fails_speech_at_once_and_an_idle_one_is_let_go() {
        let (rang, wake) = ringer();
        let mut remote = Remote::new(Program { path: "/nonexistent/nova-voxd".into(), args: Vec::new() }, wake).unwrap();
        let ticket = remote.speak("Раз.".into(), Voice::default());
        let got = until(&remote, &rang, |h| !h.is_empty());
        assert_eq!(got, [Heard::Speech(ticket, Event::Failed(crate::link::MISSING.into()))]);

        // A service that answers a key check, then idles: let go after the linger.
        let pidfile = std::env::temp_dir().join(format!("nova-voice-remote-{}.pid", std::process::id()));
        let script = format!(
            r#"echo $$ > {}; {HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":{{"missing_key":"нет"}}}}\n{{"kind":"event","id":1,"event":"key_job_done"}}\n'; exec sleep 30"#,
            pidfile.display()
        );
        let (rang, wake) = ringer();
        let remote = Remote::with_linger(sh(&script), Duration::from_millis(150), wake).unwrap();
        remote.send(Order::KeyJob(KeyJob::Check, KeyOf::OpenAi));
        let got = until(&remote, &rang, |h| h.contains(&Heard::Key(Event::KeyJobDone)));
        assert_eq!(got[0], Heard::Key(Event::MissingKey("нет".into())));
        let pid: u32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        let _ = std::fs::remove_file(&pidfile);
        let gone = || match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => true,
            Ok(stat) => stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !gone() {
            assert!(Instant::now() < deadline, "the idle service {pid} is still running");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(remote);
    }

    #[test]
    fn a_hushed_speech_says_nothing_more() {
        let script = format!(
            r#"{HELLO}; read -r a; read -r b; printf '{{"kind":"ack","id":1}}\n{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"spoken"}}\n'; read -r c; printf '{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":"spoken"}}\n'; exec sleep 5"#
        );
        let (rang, wake) = ringer();
        let mut remote = Remote::new(sh(&script), wake).unwrap();
        let first = remote.speak("Раз.".into(), Voice::default());
        remote.send(Order::Hush(first));
        let second = remote.speak("Два.".into(), Voice::default());
        let got = until(&remote, &rang, |h| !h.is_empty());
        assert_eq!(got, [Heard::Speech(second, Event::Spoken)], "nothing of the hushed one");
    }

    /// #1549: session 1 said a phrase and exited, and the client had not
    /// taken them when it started session 2. They are not session 2's: it
    /// hears only its own phrase.
    #[test]
    fn what_an_earlier_session_left_untaken_is_not_the_next_ones() {
        let script = format!(
            r#"{HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":{{"utterance":"старое"}}}}\n{{"kind":"event","id":1,"event":"exited"}}\n'; read -r b; printf '{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":{{"utterance":"новое"}}}}\n'; exec sleep 5"#
        );
        let (rang, wake) = ringer();
        let remote = Remote::new(sh(&script), wake).unwrap();
        let start = || Order::Start(SessionOptions { utterances: true, ..Default::default() });
        remote.send(start());
        // Session 1's events are in the channel (the waker rang for both), and nobody takes them.
        rung(&rang);
        remote.send(start());
        let got = until(&remote, &rang, |h| h.contains(&Heard::Session(Event::Utterance("новое".into()))));
        assert_eq!(got, [Heard::Session(Event::Utterance("новое".into()))], "nothing of session 1");
    }

    /// A key job's events are told apart from the session's, and an earlier
    /// job's `KeyJobDone` left untaken does not end the next one.
    #[test]
    fn a_key_jobs_events_are_its_own() {
        let script = format!(
            r#"{HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":{{"error":"первое"}}}}\n{{"kind":"event","id":1,"event":"key_job_done"}}\n'; read -r b; printf '{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":{{"key_ready":"ok"}}}}\n{{"kind":"event","id":2,"event":"key_job_done"}}\n'; exec sleep 5"#
        );
        let (rang, wake) = ringer();
        let remote = Remote::new(sh(&script), wake).unwrap();
        remote.send(Order::KeyJob(KeyJob::Check, KeyOf::Soniox));
        rung(&rang);
        remote.send(Order::KeyJob(KeyJob::Check, KeyOf::OpenAi));
        let got = until(&remote, &rang, |h| h.contains(&Heard::Key(Event::KeyJobDone)));
        assert_eq!(got, [Heard::Key(Event::KeyReady("ok".into())), Heard::Key(Event::KeyJobDone)], "the second job's alone");
    }
}
