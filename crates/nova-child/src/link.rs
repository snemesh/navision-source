// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's end of a service: starts it, hands its pipe to the caller's
//! event loop, reads what it says within a budget and checks its greeting.
//! What the messages mean is the caller's: a link of a crate (`nova-system`,
//! `nova-media`, `nova-tray`, `nova-voice`) wraps a [`Link`] of its
//! [`Protocol`] and keeps its own state of the messages [`Link::readable`]
//! hands back.

use crate::{Lines, Program, Service};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    marker::PhantomData,
    os::fd::BorrowedFd,
    time::Instant,
};

/// What a service and its clients agree on.
pub trait Protocol {
    /// One line the service says.
    type Message: DeserializeOwned;
    /// The service's program, also its name in the log: `nova-sysd`.
    const SERVICE: &'static str;
    /// What the log calls the client's side: `system`.
    const TOPIC: &'static str;
    /// The protocol version both sides must greet with.
    const VERSION: u32;
    /// Longest line accepted, in bytes.
    const MAX_LINE: usize;
    /// Bytes taken per [`Link::readable`] call, so a flood cannot hold up a
    /// frame; the rest is still readable on the next dispatch.
    const READ_BUDGET: usize = 256 << 10;

    /// The version `message` greets with, if it is the greeting.
    fn hello(message: &Self::Message) -> Option<u32>;
}

/// The pipe of a freshly started service, for the caller's event loop:
/// whenever it is readable, call [`Link::readable`] with `generation` and
/// the pipe, and stop watching once that says so.
pub struct Watch {
    pub generation: u64,
    pub lines: File,
}

/// Why a service could not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    /// Its program is not there.
    Missing,
    /// It is there but did not start, or its pipe could not be watched.
    Failed,
}

/// How [`Link::start`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// The service ran already.
    Already,
    /// It was started just now: whatever it must hear first goes now.
    Fresh,
}

/// Why the link gave a service up while reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// It exited, its pipe broke or it sent an endless line.
    Died,
    /// It greets with another version, or spoke before greeting.
    Mismatch,
}

/// What one [`Link::readable`] call took in.
#[derive(Debug)]
pub struct Pump<M> {
    /// Messages after the greeting, in order; the greeting itself is the link's.
    pub messages: Vec<M>,
    /// Keep watching the pipe.
    pub keep: bool,
    /// The service was given up after `messages`: whatever waited on it fails.
    pub lost: Option<Lost>,
}

struct Running {
    service: Service,
    lines: Lines,
    spawned: Instant,
    /// When it greeted; `None` while it starts.
    greeted: Option<Instant>,
}

/// One service of protocol `P`, started on demand.
pub struct Link<P: Protocol> {
    program: Program,
    watch: Box<dyn FnMut(Watch) -> bool>,
    running: Option<Running>,
    /// Counts started services; a [`Watch`] of an older one is stale.
    generation: u64,
    buffer: Box<[u8]>,
    protocol: PhantomData<fn() -> P>,
}

impl<P: Protocol> Link<P> {
    /// `watch` hands each new service's pipe to the event loop; false means
    /// it could not, and the service is given up.
    pub fn new(program: Program, watch: impl FnMut(Watch) -> bool + 'static) -> Self {
        Self { program, watch: Box::new(watch), running: None, generation: 0, buffer: vec![0; 64 << 10].into_boxed_slice(), protocol: PhantomData }
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    pub fn pid(&self) -> Option<u32> {
        self.running.as_ref().and_then(|r| r.service.pid())
    }

    /// When the running service was started.
    pub fn spawned(&self) -> Option<Instant> {
        self.running.as_ref().map(|r| r.spawned)
    }

    /// When the running service greeted; `None` while it starts.
    pub fn greeted(&self) -> Option<Instant> {
        self.running.as_ref().and_then(|r| r.greeted)
    }

    /// Starts the service unless it runs.
    pub fn start(&mut self) -> Result<Started, StartError> {
        self.start_passing(&[])
    }

    /// [`Link::start`], a fresh service getting `files` as its descriptors
    /// 3, 4, … ([`Service::spawn_passing`]).
    pub fn start_passing(&mut self, files: &[BorrowedFd<'_>]) -> Result<Started, StartError> {
        if self.running.is_some() {
            return Ok(Started::Already);
        }
        let (service, lines) = Service::spawn_passing(P::SERVICE, &self.program, files).map_err(|err| {
            tracing::warn!(%err, path = %self.program.path.display(), "{}: cannot start {}", P::TOPIC, P::SERVICE);
            if err.kind() == io::ErrorKind::NotFound { StartError::Missing } else { StartError::Failed }
        })?;
        self.generation += 1;
        tracing::debug!(pid = service.pid(), "{}: {} started", P::TOPIC, P::SERVICE);
        if !(self.watch)(Watch { generation: self.generation, lines }) {
            tracing::warn!("{}: cannot watch {}", P::TOPIC, P::SERVICE);
            return Err(StartError::Failed);
        }
        self.running = Some(Running { service, lines: Lines::new(P::MAX_LINE), spawned: Instant::now(), greeted: None });
        Ok(Started::Fresh)
    }

    /// Queues one request without waiting; false when no service reads it
    /// (none runs, or it stopped reading: [`Service::send`]).
    pub fn send(&self, request: &impl Serialize) -> bool {
        self.running.as_ref().is_some_and(|r| r.service.send(request))
    }

    /// Stops the service; `failed` when it is given up rather than let go
    /// (its end is then worth a warning). False when none ran.
    pub fn stop(&mut self, failed: bool) -> bool {
        let Some(mut running) = self.running.take() else { return false };
        running.service.failed = failed;
        if failed {
            tracing::warn!("{}: lost {}; the next want starts it again", P::TOPIC, P::SERVICE);
        }
        true
    }

    /// The pipe of service `generation` is readable: takes in what it says,
    /// up to [`Protocol::READ_BUDGET`].
    pub fn readable(&mut self, generation: u64, mut pipe: &File) -> Pump<P::Message> {
        let mut pump = Pump { messages: Vec::new(), keep: true, lost: None };
        if generation != self.generation || self.running.is_none() {
            pump.keep = false;
            return pump;
        }
        let mut budget = P::READ_BUDGET;
        let mut buffer = std::mem::take(&mut self.buffer);
        while budget > 0 && pump.lost.is_none() {
            match pipe.read(&mut buffer) {
                Ok(0) => pump.lost = Some(Lost::Died),
                Ok(n) => {
                    budget = budget.saturating_sub(n);
                    pump.lost = self.take(&buffer[..n], &mut pump.messages).err();
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => {
                    tracing::warn!(%err, "{}: cannot read from {}", P::TOPIC, P::SERVICE);
                    pump.lost = Some(Lost::Died);
                }
            }
        }
        self.buffer = buffer;
        if pump.lost.is_some() {
            self.stop(true);
            pump.keep = false;
        }
        pump
    }

    /// Takes in bytes of the pipe: messages go to `messages` until the
    /// service has to be given up.
    fn take(&mut self, bytes: &[u8], messages: &mut Vec<P::Message>) -> Result<(), Lost> {
        let Some(running) = self.running.as_mut() else { return Err(Lost::Died) };
        let mut lost = None;
        let fed = running.lines.feed(bytes, |line| {
            if lost.is_some() {
                return;
            }
            let message = match serde_json::from_slice::<P::Message>(line) {
                Ok(message) => message,
                // A newer service may say things this client does not know.
                // The line may hold private text (dictation): its length only.
                Err(_) => return tracing::debug!(bytes = line.len(), "{}: a line of {} not understood", P::TOPIC, P::SERVICE),
            };
            match (P::hello(&message), running.greeted) {
                (Some(version), _) if version != P::VERSION => {
                    tracing::warn!(version, ours = P::VERSION, "{}: {} speaks another protocol", P::TOPIC, P::SERVICE);
                    lost = Some(Lost::Mismatch);
                }
                (Some(_), None) => running.greeted = Some(Instant::now()),
                (Some(_), Some(_)) => {}
                (None, None) => {
                    tracing::warn!("{}: {} spoke before greeting", P::TOPIC, P::SERVICE);
                    lost = Some(Lost::Mismatch);
                }
                (None, Some(_)) => messages.push(message),
            }
        });
        if fed.is_err() {
            tracing::warn!(limit = P::MAX_LINE, "{}: {} sent an endless line", P::TOPIC, P::SERVICE);
            return Err(Lost::Died);
        }
        lost.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Said {
        Hello { protocol: u32 },
        Word { text: String },
    }

    struct Test;

    impl Protocol for Test {
        type Message = Said;
        const SERVICE: &'static str = "test-service";
        const TOPIC: &'static str = "test";
        const VERSION: u32 = 3;
        const MAX_LINE: usize = 64;

        fn hello(message: &Said) -> Option<u32> {
            match message {
                Said::Hello { protocol } => Some(*protocol),
                _ => None,
            }
        }
    }

    /// A link to `sh -c script`, with the pipes it handed out.
    fn rig(script: &str) -> (Link<Test>, Rc<RefCell<Vec<Watch>>>) {
        let pipes = Rc::new(RefCell::new(Vec::new()));
        let handed = pipes.clone();
        let program = Program { path: "sh".into(), args: vec!["-c".into(), script.into()] };
        let link = Link::new(program, move |w| {
            handed.borrow_mut().push(w);
            true
        });
        (link, pipes)
    }

    /// Reads the latest pipe until the service is lost or `words` messages came.
    fn pump(link: &mut Link<Test>, pipes: &RefCell<Vec<Watch>>, words: usize) -> (Vec<Said>, Option<Lost>) {
        let (generation, pipe) = pipes.borrow().last().map(|w| (w.generation, w.lines.try_clone().unwrap())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut got = Vec::new();
        loop {
            let pump = link.readable(generation, &pipe);
            got.extend(pump.messages);
            if pump.lost.is_some() || got.len() >= words {
                return (got, pump.lost);
            }
            assert!(pump.keep && Instant::now() < deadline, "gave up waiting; got {got:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn messages_after_the_greeting_come_back_and_the_end_is_a_death() {
        let (mut link, pipes) = rig(r#"echo '{"kind":"hello","protocol":3}'; echo 'not json'; echo '{"kind":"word","text":"да"}'"#);
        assert_eq!(link.start(), Ok(Started::Fresh));
        assert_eq!(link.start(), Ok(Started::Already));
        let (got, lost) = pump(&mut link, &pipes, 2);
        assert_eq!(got, [Said::Word { text: "да".into() }]);
        assert_eq!(lost, Some(Lost::Died));
        assert!(!link.running());
        assert_eq!(link.start(), Ok(Started::Fresh), "started again");
        assert_eq!(pipes.borrow().len(), 2);
    }

    #[test]
    fn another_version_or_no_greeting_is_a_mismatch() {
        for script in [r#"echo '{"kind":"hello","protocol":9}'; exec sleep 30"#, r#"echo '{"kind":"word","text":"x"}'; exec sleep 30"#] {
            let (mut link, pipes) = rig(script);
            link.start().unwrap();
            assert_eq!(pump(&mut link, &pipes, 1), (Vec::new(), Some(Lost::Mismatch)), "{script}");
            assert!(!link.running());
        }
    }

    #[test]
    fn an_endless_line_gives_the_service_up() {
        let (mut link, pipes) = rig(r#"echo '{"kind":"hello","protocol":3}'; head -c 500 /dev/zero | tr '\0' x; exec sleep 30"#);
        link.start().unwrap();
        assert_eq!(pump(&mut link, &pipes, 1).1, Some(Lost::Died));
    }

    #[test]
    fn a_stale_watch_is_dropped() {
        let (mut link, pipes) = rig("exec sleep 30");
        link.start().unwrap();
        let old = pipes.borrow()[0].lines.try_clone().unwrap();
        assert!(link.stop(false));
        assert!(!link.stop(false));
        link.start().unwrap();
        assert!(!link.readable(1, &old).keep);
        assert!(link.readable(2, &pipes.borrow()[1].lines).keep);
    }

    #[test]
    fn a_missing_program_or_a_failed_watch_is_a_start_error() {
        let mut link = Link::<Test>::new(Program { path: "/nonexistent/test-service".into(), args: Vec::new() }, |_| true);
        assert_eq!(link.start(), Err(StartError::Missing));
        let mut link = Link::<Test>::new(Program { path: "sh".into(), args: vec!["-c".into(), "exec sleep 30".into()] }, |_| false);
        assert_eq!(link.start(), Err(StartError::Failed));
        assert!(!link.running());
    }
}
