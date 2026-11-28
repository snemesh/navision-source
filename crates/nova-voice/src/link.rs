// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's end of `nova-voxd` (the compositor's, or a window's through
//! [`crate::remote`]): starts the service, sends it requests and turns what
//! it says into [`Event`]s. Nothing here blocks the caller: the service runs
//! behind a [`nova_child::Link`], so requests go out through a writer thread
//! and messages come in through a non-blocking pipe that the caller's event
//! loop watches ([`Watch`]).
//!
//! A service that exits, crashes, does not introduce itself within
//! [`START_TIMEOUT`] or then leaves a request unacknowledged for
//! [`ACK_TIMEOUT`] is stopped; the session, key job and speeches it had end
//! with an error, and the next request starts a fresh service.

use crate::wire::{Event, KeyJob, KeyOf, Message, Priority, Request, SessionOptions, Sink, Voice, PROTOCOL};
use nova_child::{Lost, Program, Protocol, StartError, Started};
use std::{
    collections::VecDeque,
    fs::File,
    time::{Duration, Instant},
};

pub use nova_child::Watch;

pub const DIED: &str = "Служба диктовки остановилась: попробуйте ещё раз";
pub const SILENT: &str = "Служба диктовки не отвечает: попробуйте ещё раз";
pub const MISSING: &str = "Не найдена служба диктовки nova-voxd: пересоберите Navision";
pub const START_FAILED: &str = "Не удалось запустить службу диктовки nova-voxd";
pub const MISMATCH: &str = "Служба диктовки от другой сборки: пересоберите и перезапустите Navision";

/// How long the service may take to acknowledge a request. It acks before
/// doing any work, so only a hung (or stopped) service misses this.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a just started service may take to introduce itself before the
/// acks are timed: starting a process on a machine busy building can take
/// seconds, and that is not a hang. Requests sent meanwhile are timed from
/// its greeting.
pub const START_TIMEOUT: Duration = Duration::from_secs(20);
/// Hushed speeches whose [`Event::Heard`] is still awaited, at most: it
/// comes within moments of the hush (the service answers at once), so the
/// last few are plenty; a count, not a clock.
const HUSHED_KEPT: usize = 16;

/// The protocol of `nova-voxd`.
pub struct Voxd;

impl Protocol for Voxd {
    type Message = Message;
    const SERVICE: &'static str = "nova-voxd";
    const TOPIC: &'static str = "vox";
    const VERSION: u32 = PROTOCOL;
    /// A hypothesis carries the whole text so far.
    const MAX_LINE: usize = 16 << 20;

    fn hello(message: &Message) -> Option<u32> {
        match message {
            Message::Hello { protocol } => Some(*protocol),
            _ => None,
        }
    }
}

/// Sessions and key jobs through `nova-voxd`, started on first use and
/// started again after it dies.
pub struct Link {
    link: nova_child::Link<Voxd>,
    /// Requests sent to the running service and not yet acknowledged, oldest first.
    unacked: VecDeque<(u64, Instant)>,
    next_id: u64,
    /// The session whose events are wanted.
    session: Option<u64>,
    /// The key job whose events are wanted, and whether it only checks the key.
    job: Option<(u64, bool)>,
    /// Events of sessions (with the session's id) and of key jobs (`None`):
    /// a new session drops what an earlier one left here unread.
    events: VecDeque<(Option<u64>, Event)>,
    /// Speeches queued or being heard, by id, until `spoken`, `failed` or `cut`.
    speeches: Vec<u64>,
    /// Speeches hushed whose last word — how much of them was heard — has
    /// not come yet, the latest last ([`HUSHED_KEPT`]).
    hushed: VecDeque<u64>,
    /// Jobs asked for (lists of voices, the voice page's keys, checks,
    /// samples, cloned voices), by id, until their last event
    /// ([`Event::ends_job`]).
    jobs: Vec<u64>,
    speech_events: VecDeque<(u64, Event)>,
    ack_timeout: Duration,
}

impl Link {
    /// `watch` hands each new service's message pipe to the event loop;
    /// false means it could not, and the service is given up.
    pub fn new(program: Program, watch: impl FnMut(Watch) -> bool + 'static) -> Self {
        Self {
            link: nova_child::Link::new(program, watch),
            unacked: VecDeque::new(),
            next_id: 1,
            session: None,
            job: None,
            events: VecDeque::new(),
            speeches: Vec::new(),
            hushed: VecDeque::new(),
            jobs: Vec::new(),
            speech_events: VecDeque::new(),
            ack_timeout: ACK_TIMEOUT,
        }
    }

    /// Tests stop a silent service sooner than [`ACK_TIMEOUT`].
    pub fn set_ack_timeout(&mut self, timeout: Duration) {
        self.ack_timeout = timeout;
    }

    /// Starts a session; events of an earlier one are no longer delivered,
    /// those already read but not taken included: the compositor reads the
    /// pipe in one dispatch and takes the events in the next pass, and a
    /// session started between them got the old one's words and `Exited`
    /// (the conversation's phrase typed into the dictation's field, a new
    /// microphone left with no listener).
    pub fn start(&mut self, options: SessionOptions) {
        self.cancel();
        self.events.retain(|(session, _)| session.is_none());
        let id = self.take_id();
        self.session = Some(id);
        self.send(Request::Start { id, options }, true);
    }

    /// A frame of the session's sound, for a session started with
    /// [`crate::Source::Client`] ([`crate::audio`]: s16le 16 kHz mono, at most
    /// 20 ms, `seq` only grows). Nothing goes without a session; nothing
    /// starts the service.
    pub fn audio(&mut self, seq: u64, pcm: Vec<u8>) {
        if let Some(id) = self.session {
            self.send(Request::Audio { id, seq, pcm: crate::Samples(pcm) }, false);
        }
    }

    /// The session's sound before frame `seq` was lost: its phrase ends there.
    pub fn discontinuity(&mut self, seq: u64) {
        if let Some(id) = self.session {
            self.send(Request::Discontinuity { id, seq }, false);
        }
    }

    /// Ends the recording; the session still delivers its final text.
    pub fn stop(&mut self) {
        if let Some(id) = self.session {
            self.send(Request::Stop { id }, false);
        }
    }

    /// Drops the session: nothing more of it is delivered, not even `Exited`,
    /// nor what came of it and was not taken yet.
    pub fn cancel(&mut self) {
        if let Some(id) = self.session.take() {
            self.events.retain(|(session, _)| *session != Some(id));
            self.send(Request::Cancel { id }, false);
        }
    }

    /// A job on the Soniox key.
    pub fn key_job(&mut self, job: KeyJob) {
        self.key_job_of(job, KeyOf::Soniox);
    }

    /// A job on the key of `of`; events of an earlier job are no longer
    /// delivered, nor what came of it and was not taken yet: its
    /// `KeyJobDone` would end this one for whoever reads the events.
    pub fn key_job_of(&mut self, job: KeyJob, of: KeyOf) {
        // A session's events carry its id; a key job's carry none.
        self.events.retain(|(session, _)| session.is_some());
        let id = self.take_id();
        self.job = Some((id, job == KeyJob::Check));
        self.send(Request::key_job_of(id, job, of), true);
    }

    /// Queues `text` to be read aloud; its events come with the id returned
    /// ([`Link::speech_events`]).
    pub fn speak(&mut self, text: String, voice: Voice) -> u64 {
        self.say(text, voice, Priority::Normal, false)
    }

    /// Queues `text` by `priority`; with `more` the speech stays open for
    /// [`Link::append`]. Its events come with the id returned.
    pub fn say(&mut self, text: String, voice: Voice, priority: Priority, more: bool) -> u64 {
        self.say_to(text, voice, priority, more, Sink::Speakers)
    }

    /// [`Link::say`] into `sink`: [`Sink::Client`] gives its sound back as
    /// [`Event::Chunk`]s and [`Event::Spans`] among its events instead of
    /// playing it here.
    pub fn say_to(&mut self, text: String, voice: Voice, priority: Priority, more: bool, sink: Sink) -> u64 {
        self.say_within(text, voice, priority, more, sink, None)
    }

    /// [`Link::say_to`] given at most `ahead` samples beyond what the client
    /// said it took ([`Link::took`]): the service waits for the client
    /// rather than make the whole speech at once. `None`: no window.
    pub fn say_within(&mut self, text: String, voice: Voice, priority: Priority, more: bool, sink: Sink, ahead: Option<u64>) -> u64 {
        let id = self.take_id();
        self.speeches.push(id);
        self.send(Request::Speak { id, text, voice, priority, more, sink, ahead }, true);
        id
    }

    /// The client took speech `id`'s sound before sample `through`: a speech
    /// asked with a window gives more. A speech that ended takes nothing.
    pub fn took(&mut self, id: u64, through: u64) {
        if self.speeches.contains(&id) {
            self.send(Request::Took { id, through }, false);
        }
    }

    /// More text of the open speech `id`; `more: false` closes it. A speech
    /// that already ended takes nothing.
    pub fn append(&mut self, id: u64, text: String, more: bool) {
        if self.speeches.contains(&id) {
            self.send(Request::Append { id, text, more }, false);
        }
    }

    /// Asks for the voices of `voice`'s provider: `voices` or `failed` comes
    /// with the id returned, among [`Link::speech_events`].
    pub fn voices(&mut self, voice: Voice) -> u64 {
        self.ask(|id| Request::Voices { id, voice })
    }

    /// Sends the job `make` builds with a fresh id; its events come with
    /// that id among [`Link::speech_events`] until its last one.
    pub fn ask(&mut self, make: impl FnOnce(u64) -> Request) -> u64 {
        let id = self.take_id();
        self.jobs.push(id);
        self.send(make(id), true);
        id
    }

    /// Ends job `id` early (a recording): it still reports its end.
    pub fn finish(&mut self, id: u64) {
        if self.jobs.contains(&id) {
            self.send(Request::Stop { id }, false);
        }
    }

    /// Silences speech `id` (or drops it from the queue), or drops job `id`
    /// (a file playing): nothing more of it is delivered, but how much of a
    /// speech was heard ([`Event::Heard`]).
    pub fn hush(&mut self, id: u64) {
        if let Some(at) = self.speeches.iter().position(|&s| s == id) {
            self.speeches.remove(at);
            if self.hushed.len() == HUSHED_KEPT {
                self.hushed.pop_front();
            }
            self.hushed.push_back(id);
            self.send(Request::Stop { id }, false);
        } else if let Some(at) = self.jobs.iter().position(|&s| s == id) {
            self.jobs.remove(at);
            self.send(Request::Stop { id }, false);
        }
    }

    /// Pauses speech `id` (`paused`): silent, its sound kept; or lets it go
    /// on from where it was heard. A speech that ended takes nothing.
    pub fn hold(&mut self, id: u64, paused: bool) {
        if self.speeches.contains(&id) {
            self.send(if paused { Request::Pause { id } } else { Request::Resume { id } }, false);
        }
    }

    /// Speeches queued or being heard.
    pub fn speeches(&self) -> &[u64] {
        &self.speeches
    }

    /// A session was started and has not exited yet.
    pub fn session_active(&self) -> bool {
        self.session.is_some()
    }

    /// Events of the session and the key job, in order.
    pub fn events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..).map(|(_, event)| event)
    }

    /// The same, each told apart: of the session (`true`) or of the key job,
    /// for a caller that hands them on ([`crate::Remote`]).
    pub fn events_apart(&mut self) -> impl Iterator<Item = (bool, Event)> + '_ {
        self.events.drain(..).map(|(session, event)| (session.is_some(), event))
    }

    /// Events of speeches, with their ids, in order.
    pub fn speech_events(&mut self) -> std::collections::vec_deque::Drain<'_, (u64, Event)> {
        self.speech_events.drain(..)
    }

    /// A request waits for its ack, so [`Link::tick`] has a deadline to keep.
    pub fn waiting(&self) -> bool {
        self.link.running() && !self.unacked.is_empty()
    }

    /// When the oldest unanswered request is overdue: [`Link::tick`] then
    /// gives the service up.
    pub fn ack_deadline(&self) -> Option<Instant> {
        let spawned = self.link.spawned()?;
        let (_, sent) = self.unacked.front()?;
        Some(match self.link.greeted() {
            Some(greeted) => (*sent).max(greeted) + self.ack_timeout,
            None => spawned + START_TIMEOUT.max(self.ack_timeout),
        })
    }

    /// The service runs with nothing to do: no session, no key job, no
    /// speech, no request unanswered.
    pub fn idle(&self) -> bool {
        self.link.running() && self.session.is_none() && self.job.is_none() && self.speeches.is_empty() && self.jobs.is_empty() && !self.waiting()
    }

    /// Stop an [idle](Link::idle) service; the next request starts it again.
    pub fn release(&mut self) {
        if self.idle() {
            tracing::debug!("vox: nova-voxd is not needed now");
            self.link.stop(false);
            self.unacked.clear();
        }
    }

    /// Stops a service that left a request unanswered for too long.
    pub fn tick(&mut self, now: Instant) {
        if !self.ack_deadline().is_some_and(|at| now >= at) {
            return;
        }
        if self.link.greeted().is_some() {
            tracing::warn!(timeout_ms = self.ack_timeout.as_millis() as u64, "vox: nova-voxd does not acknowledge a request; stopping it");
        } else {
            tracing::warn!(timeout_s = START_TIMEOUT.as_secs(), "vox: nova-voxd did not start in time; stopping it");
        }
        self.lost(SILENT);
    }

    /// The running service's process id.
    pub fn pid(&self) -> Option<u32> {
        self.link.pid()
    }

    /// The message pipe of service `generation` is readable: takes in what it
    /// says, up to a budget. False: stop watching that pipe, its service is
    /// gone or replaced.
    pub fn readable(&mut self, generation: u64, pipe: &File) -> bool {
        let pump = self.link.readable(generation, pipe);
        for message in pump.messages {
            self.on_message(message);
        }
        if let Some(lost) = pump.lost {
            self.lost(match lost {
                Lost::Died => DIED,
                Lost::Mismatch => MISMATCH,
            });
        }
        pump.keep
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn send(&mut self, request: Request, spawn: bool) {
        if !self.link.running() {
            if !spawn {
                return;
            }
            match self.link.start() {
                Ok(Started::Fresh) => {
                    tracing::info!(pid = self.link.pid(), "vox: nova-voxd started");
                    self.unacked.clear();
                }
                Ok(Started::Already) => {}
                Err(err) => {
                    self.lost(if err == StartError::Missing { MISSING } else { START_FAILED });
                    return;
                }
            }
        }
        if self.link.send(&request) {
            self.unacked.push_back((request.id(), Instant::now()));
        } else {
            // The writer thread is gone: the service closed its stdin.
            self.lost(DIED);
        }
    }

    fn on_message(&mut self, message: Message) {
        match message {
            Message::Hello { .. } => {}
            Message::Ack { id } => {
                // Acks come in request order; Stop and Cancel reuse the session's id.
                match self.unacked.iter().position(|(sent, _)| *sent == id) {
                    Some(at) => drop(self.unacked.remove(at)),
                    None => tracing::warn!(id, "vox: unexpected ack from nova-voxd"),
                }
            }
            Message::Event { id, event } => self.on_event(id, event),
        }
    }

    fn on_event(&mut self, id: u64, event: Event) {
        if self.session == Some(id) {
            if event == Event::Exited {
                self.session = None;
            }
            self.events.push_back((Some(id), event));
        } else if self.job.is_some_and(|(job, _)| job == id) {
            if event == Event::KeyJobDone {
                self.job = None;
            }
            self.events.push_back((None, event));
        } else if let Some(at) = self.speeches.iter().position(|&s| s == id) {
            if matches!(event, Event::Spoken | Event::Failed(_) | Event::Cut) {
                self.speeches.remove(at);
            }
            self.speech_events.push_back((id, event));
        } else if let Some(at) = self.jobs.iter().position(|&s| s == id) {
            if event.ends_job() {
                self.jobs.remove(at);
            }
            self.speech_events.push_back((id, event));
        } else if let Some(at) = self.hushed.iter().position(|&s| s == id).filter(|_| matches!(event, Event::Heard { .. })) {
            // A hushed speech's last word: how much of it was heard.
            self.hushed.remove(at);
            self.speech_events.push_back((id, event));
        }
        // Anything else belongs to a cancelled session, a forgotten job or a hushed speech.
    }

    /// The service is gone (or is given up now): whoever waits on it hears `reason`.
    fn lost(&mut self, reason: &str) {
        if self.link.stop(true) {
            tracing::warn!(reason, "vox: lost nova-voxd");
        }
        self.unacked.clear();
        if let Some(id) = self.session.take() {
            self.events.push_back((Some(id), Event::Error(reason.into())));
            self.events.push_back((Some(id), Event::Exited));
        }
        if let Some((_, check)) = self.job.take() {
            // Without the service the key cannot be confirmed. The check runs
            // at startup, so it only marks Vox unconfigured, with no error orb.
            self.events.push_back((None, if check { Event::MissingKey(reason.into()) } else { Event::Error(reason.into()) }));
            self.events.push_back((None, Event::KeyJobDone));
        }
        self.hushed.clear();
        for id in self.speeches.drain(..).chain(self.jobs.drain(..)) {
            self.speech_events.push_back((id, Event::Failed(reason.into())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Secret;
    use std::{cell::RefCell, os::fd::AsRawFd, rc::Rc};

    /// A link to `sh -c script`, with its watched pipes.
    struct Rig {
        link: Link,
        pipes: Rc<RefCell<Vec<Watch>>>,
    }

    impl Rig {
        fn new(script: &str) -> Self {
            Self::program(Program { path: "sh".into(), args: vec!["-c".into(), script.into()] })
        }

        fn program(program: Program) -> Self {
            let pipes = Rc::new(RefCell::new(Vec::new()));
            let watched = pipes.clone();
            let link = Link::new(program, move |w| {
                watched.borrow_mut().push(w);
                true
            });
            Self { link, pipes }
        }

        /// Reads every watched pipe until `done` holds for the events so far.
        fn until(&mut self, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
            let deadline = Instant::now() + PATIENCE;
            let mut got: Vec<Event> = self.link.events().collect();
            while !done(&got) {
                assert!(Instant::now() < deadline, "timed out with {got:?}");
                self.step(deadline);
                got.extend(self.link.events());
            }
            got
        }

        /// One turn of the event loop the way the compositor runs it: sleep
        /// until a pipe is readable or the link's ack deadline (or
        /// `deadline`) comes, then read and tick.
        fn step(&mut self, deadline: Instant) {
            let wake = self.link.ack_deadline().map_or(deadline, |at| at.min(deadline));
            let wait = wake.saturating_duration_since(Instant::now());
            let mut fds: Vec<libc::pollfd> = self.pipes.borrow().iter().map(|w| libc::pollfd { fd: w.lines.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
            // SAFETY: `fds` holds live descriptors of the pipes watched.
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait.as_millis().min(i32::MAX as u128) as i32) };
            let link = &mut self.link;
            self.pipes.borrow_mut().retain(|w| link.readable(w.generation, &w.lines));
            self.link.tick(Instant::now());
        }
    }

    /// How long a test waits for what must come, on a loaded machine.
    const PATIENCE: Duration = Duration::from_secs(60);

    const HELLO: &str = r#"printf '{"kind":"hello","protocol":11}\n'"#;

    fn gone(pid: u32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => true,
            Ok(stat) => stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')),
        }
    }

    #[test]
    fn missing_service_fails_requests_at_once() {
        let mut rig = Rig::program(Program { path: "/nonexistent/nova-voxd".into(), args: Vec::new() });
        rig.link.start(SessionOptions::default());
        assert!(!rig.link.session_active());
        let events: Vec<_> = rig.link.events().collect();
        assert_eq!(events, [Event::Error(MISSING.into()), Event::Exited]);
        // The startup check only marks Vox unconfigured.
        rig.link.key_job(KeyJob::Check);
        assert_eq!(rig.link.events().collect::<Vec<_>>(), [Event::MissingKey(MISSING.into()), Event::KeyJobDone]);
        rig.link.key_job(KeyJob::Store(Secret("k".into())));
        assert_eq!(rig.link.events().collect::<Vec<_>>(), [Event::Error(MISSING.into()), Event::KeyJobDone]);
        assert!(rig.pipes.borrow().is_empty());
        assert!(!rig.link.waiting());
    }

    #[test]
    fn service_death_ends_the_session_with_an_error_and_a_new_one_starts() {
        let script = format!(
            r#"{HELLO}; read -r line; id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/'); printf '{{"kind":"ack","id":%s}}\n{{"kind":"event","id":%s,"event":"recording"}}\n' "$id" "$id"; sleep 0.1; exit 3"#
        );
        let mut rig = Rig::new(&script);
        rig.link.start(SessionOptions::default());
        let first = rig.link.pid().expect("started");
        let events = rig.until(|e| e.contains(&Event::Exited));
        assert_eq!(events, [Event::Recording, Event::Error(DIED.into()), Event::Exited]);
        assert!(!rig.link.session_active());
        assert_eq!(rig.link.pid(), None);
        // The dead service's pipe is no longer watched.
        assert!(rig.pipes.borrow().is_empty());
        // The next session starts a new service.
        rig.link.start(SessionOptions::default());
        let second = rig.link.pid().expect("started again");
        assert_ne!(first, second);
        let events = rig.until(|e| e.contains(&Event::Exited));
        assert_eq!(events, [Event::Recording, Event::Error(DIED.into()), Event::Exited]);
    }

    #[test]
    fn an_idle_service_is_let_go_and_started_again_when_needed() {
        let script = format!(r#"{HELLO}; read -r line; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"exited"}}\n'; exec sleep 5"#);
        let mut rig = Rig::new(&script);
        assert!(!rig.link.idle() && rig.link.ack_deadline().is_none(), "nothing runs yet");
        rig.link.start(SessionOptions::default());
        assert!(rig.link.ack_deadline().is_some_and(|at| at > Instant::now()), "the start waits for its ack");
        rig.link.release();
        assert!(rig.link.pid().is_some(), "a session runs: not let go");
        rig.until(|e| e.contains(&Event::Exited));
        assert!(rig.link.idle() && rig.link.ack_deadline().is_none());
        rig.link.release();
        assert_eq!(rig.link.pid(), None, "stopped");
        rig.link.start(SessionOptions::default());
        assert!(rig.link.pid().is_some(), "the next request starts it again");
    }

    #[test]
    fn events_of_other_ids_are_dropped() {
        let script = format!(
            r#"{HELLO}; read -r line; printf 'not json\n{{"kind":"ack","id":1}}\n{{"kind":"event","id":99,"event":{{"final":"чужое"}}}}\n{{"kind":"event","id":1,"event":{{"level":0.25}}}}\n{{"kind":"event","id":1,"event":"exited"}}\n'; exec sleep 5"#
        );
        let mut rig = Rig::new(&script);
        rig.link.start(SessionOptions::default());
        let events = rig.until(|e| e.contains(&Event::Exited));
        assert_eq!(events, [Event::Level(0.25), Event::Exited]);
        assert!(!rig.link.session_active());
        assert!(!rig.link.waiting(), "the ack arrived");
        assert!(rig.link.pid().is_some(), "an unreadable line does not stop the service");
    }

    /// Review 13.11: the compositor read a conversation's words and its end,
    /// then started dictation before taking them: they were the dictation's.
    #[test]
    fn what_an_earlier_session_left_unread_is_not_the_next_ones() {
        let script = format!(
            r#"{HELLO}; read -r line; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":{{"hypothesis":{{"final_text":"старое","tail":""}}}}}}\n{{"kind":"event","id":1,"event":"exited"}}\n'; read -r b; read -r c; printf '{{"kind":"ack","id":2}}\n{{"kind":"ack","id":3}}\n{{"kind":"event","id":3,"event":{{"level":0.5}}}}\n{{"kind":"event","id":3,"event":"exited"}}\n'; exec sleep 5"#
        );
        let mut rig = Rig::new(&script);
        rig.link.start(SessionOptions::default());
        let deadline = Instant::now() + PATIENCE;
        while rig.link.session_active() {
            rig.step(deadline);
        }
        // Read, not taken: the old session's words and end are not the new one's.
        rig.link.key_job(KeyJob::Check);
        rig.link.start(SessionOptions::default());
        assert_eq!(rig.until(|e| e.contains(&Event::Exited)), [Event::Level(0.5), Event::Exited]);
    }

    #[test]
    fn another_protocol_is_refused() {
        let mut rig = Rig::new(r#"printf '{"kind":"hello","protocol":999}\n'; exec sleep 5"#);
        rig.link.start(SessionOptions::default());
        let pid = rig.link.pid().unwrap();
        let events = rig.until(|e| e.contains(&Event::Exited));
        assert_eq!(events, [Event::Error(MISMATCH.into()), Event::Exited]);
        let deadline = Instant::now() + PATIENCE;
        while !gone(pid) {
            assert!(Instant::now() < deadline, "service {pid} still running");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_slow_start_is_not_taken_for_a_hang() {
        // Greets only after more than the ack timeout: a machine busy building.
        let script = format!(r#"sleep 0.5; {HELLO}; read -r line; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"exited"}}\n'; exec sleep 5"#);
        let mut rig = Rig::new(&script);
        rig.link.set_ack_timeout(Duration::from_millis(150));
        rig.link.start(SessionOptions::default());
        let pid = rig.link.pid().expect("started");
        assert!(rig.link.ack_deadline().is_some_and(|at| at >= Instant::now() + Duration::from_secs(1)), "the start has its own allowance");
        let events = rig.until(|e| e.contains(&Event::Exited));
        assert_eq!(events, [Event::Exited], "no error: the service was only slow to start");
        assert_eq!(rig.link.pid(), Some(pid), "the same service");
    }

    #[test]
    fn silent_service_is_stopped_and_replaced() {
        let mut rig = Rig::new(&format!("{HELLO}; exec sleep 30"));
        rig.link.set_ack_timeout(Duration::from_millis(150));
        // Before the request is sent: the timeout counts from the send, and
        // a test thread put to sleep between the two (a loaded machine)
        // would otherwise see less than 150 ms.
        let started = Instant::now();
        rig.link.key_job(KeyJob::Check);
        assert!(rig.link.waiting());
        let pid = rig.link.pid().unwrap();
        let events = rig.until(|e| e.contains(&Event::KeyJobDone));
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert_eq!(events, [Event::MissingKey(SILENT.into()), Event::KeyJobDone]);
        assert!(!rig.link.waiting());
        // Generous: the loop ends as soon as it is gone.
        let deadline = Instant::now() + PATIENCE;
        while !gone(pid) {
            assert!(Instant::now() < deadline, "silent service {pid} was not stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
        // A store goes to a new service and fails loudly.
        rig.link.key_job(KeyJob::Store(Secret("k".into())));
        assert_ne!(rig.link.pid(), Some(pid));
        let events = rig.until(|e| e.contains(&Event::KeyJobDone));
        assert_eq!(events, [Event::Error(SILENT.into()), Event::KeyJobDone]);
    }

    #[test]
    fn a_failed_watch_gives_the_service_up() {
        let mut link = Link::new(Program { path: "sh".into(), args: vec!["-c".into(), "exec sleep 30".into()] }, |_| false);
        link.start(SessionOptions::default());
        assert_eq!(link.events().collect::<Vec<_>>(), [Event::Error(START_FAILED.into()), Event::Exited]);
        assert_eq!(link.pid(), None);
    }

    #[test]
    fn cancel_and_stop_never_start_a_service() {
        let mut rig = Rig::program(Program { path: "/nonexistent/nova-voxd".into(), args: Vec::new() });
        rig.link.stop();
        rig.link.cancel();
        rig.link.hush(1);
        assert!(rig.link.events().next().is_none());
        assert!(rig.pipes.borrow().is_empty());
    }

    impl Rig {
        /// Reads every watched pipe until `done` holds for the speech events so far.
        fn until_spoken(&mut self, done: impl Fn(&[(u64, Event)]) -> bool) -> Vec<(u64, Event)> {
            let deadline = Instant::now() + PATIENCE;
            let mut got: Vec<(u64, Event)> = self.link.speech_events().collect();
            while !done(&got) {
                assert!(Instant::now() < deadline, "timed out with {got:?}");
                self.step(deadline);
                got.extend(self.link.speech_events());
            }
            got
        }
    }

    #[test]
    fn speeches_report_by_id_and_a_hushed_one_goes_quiet() {
        // Speech 1 is read; speech 2 is hushed, and what the service still says of it is dropped —
        // but how much of it was heard, its last word, once.
        let script = format!(
            r#"{HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"speaking"}}\n{{"kind":"event","id":1,"event":"spoken"}}\n'; read -r b; read -r c; printf '{{"kind":"ack","id":2}}\n{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":{{"heard":{{"chars":5,"exact":true}}}}}}\n{{"kind":"event","id":2,"event":{{"heard":{{"chars":6}}}}}}\n{{"kind":"event","id":2,"event":"spoken"}}\n'; exec sleep 5"#
        );
        let mut rig = Rig::new(&script);
        let first = rig.link.speak("Раз.".into(), Voice::default());
        let second = rig.link.speak("Два.".into(), Voice::default());
        assert_eq!((first, second), (1, 2));
        assert_eq!(rig.link.speeches(), [1, 2]);
        rig.link.hush(second);
        let heard = (2, Event::Heard { chars: 5, exact: true });
        let events = rig.until_spoken(|e| e.contains(&(1, Event::Spoken)) && e.contains(&heard));
        let deadline = Instant::now() + PATIENCE;
        while rig.link.waiting() {
            assert!(Instant::now() < deadline);
            let link = &mut rig.link;
            rig.pipes.borrow_mut().retain(|w| link.readable(w.generation, &w.lines));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(events, [(1, Event::Speaking), (1, Event::Spoken), heard], "the hushed speech says only how much was heard");
        assert!(rig.link.speech_events().next().is_none(), "once, and nothing more");
        assert!(rig.link.speeches().is_empty() && rig.link.idle());
    }

    #[test]
    fn speeches_fail_when_the_service_dies() {
        let script = format!(r#"{HELLO}; read -r a; printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"speaking"}}\n'; exit 1"#);
        let mut rig = Rig::new(&script);
        rig.link.speak("Раз.".into(), Voice::default());
        let events = rig.until_spoken(|e| e.iter().any(|(_, e)| matches!(e, Event::Failed(_))));
        assert_eq!(events, [(1, Event::Speaking), (1, Event::Failed(DIED.into()))]);
        assert!(rig.link.speeches().is_empty());
        let mut missing = Rig::program(Program { path: "/nonexistent/nova-voxd".into(), args: Vec::new() });
        let id = missing.link.speak("Раз.".into(), Voice::default());
        assert_eq!(missing.link.speech_events().collect::<Vec<_>>(), [(id, Event::Failed(MISSING.into()))]);
    }

    #[test]
    fn open_speeches_take_appends_until_they_end_and_voice_lists_come_by_id() {
        // Speech 1 is open: its append goes out; it is cut. Then a voice list (id 2).
        let script = format!(
            r#"{HELLO}; read -r a; read -r b; printf '{{"kind":"ack","id":1}}\n{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":"cut"}}\n'; case "$b" in *'"op":"append"'*) ;; *) exit 1;; esac; read -r c; printf '{{"kind":"ack","id":2}}\n{{"kind":"event","id":2,"event":{{"voices":[{{"id":"Andrei","gender":"male"}}]}}}}\n'; exec sleep 5"#
        );
        let mut rig = Rig::new(&script);
        let id = rig.link.say("Сейчас".into(), Voice::default(), Priority::Conversation, true);
        rig.link.append(id, " посмотрю".into(), false);
        let events = rig.until_spoken(|e| e.contains(&(1, Event::Cut)));
        assert_eq!(events, [(1, Event::Cut)]);
        assert!(rig.link.speeches().is_empty(), "a cut speech has ended");
        rig.link.append(id, "поздно".into(), false);
        let list = rig.link.voices(Voice::default());
        assert!(!rig.link.idle(), "a list is awaited");
        let events = rig.until_spoken(|e| e.iter().any(|(_, e)| matches!(e, Event::Voices(_))));
        let Event::Voices(voices) = &events[0].1 else { panic!("{events:?}") };
        assert_eq!((events[0].0, voices[0].id.as_str()), (list, "Andrei"));
        let mut missing = Rig::program(Program { path: "/nonexistent/nova-voxd".into(), args: Vec::new() });
        let id = missing.link.voices(Voice::default());
        assert_eq!(missing.link.speech_events().collect::<Vec<_>>(), [(id, Event::Failed(MISSING.into()))]);
    }

    #[test]
    fn key_jobs_of_speech_say_whose_key() {
        let script = format!(r#"{HELLO}; read -r line; case "$line" in *'"of":"openai"'*) printf '{{"kind":"ack","id":1}}\n{{"kind":"event","id":1,"event":{{"key_ready":"ok"}}}}\n{{"kind":"event","id":1,"event":"key_job_done"}}\n';; esac; exec sleep 5"#);
        let mut rig = Rig::new(&script);
        rig.link.key_job_of(KeyJob::Check, KeyOf::OpenAi);
        let events = rig.until(|e| e.contains(&Event::KeyJobDone));
        assert_eq!(events, [Event::KeyReady("ok".into()), Event::KeyJobDone]);
    }

    /// An earlier key job's events, read from the service and not taken yet,
    /// are not the next job's; a session's events stay.
    #[test]
    fn what_an_earlier_key_job_left_untaken_is_not_the_next_ones() {
        let mut rig = Rig::new(&format!("{HELLO}; exec sleep 30"));
        rig.link.start(SessionOptions::default());
        let session = rig.link.session.expect("a session");
        rig.link.on_event(session, Event::Recording);
        rig.link.key_job(KeyJob::Check);
        let job = rig.link.job.expect("a key job").0;
        rig.link.on_event(job, Event::KeyReady("old".into()));
        rig.link.on_event(job, Event::KeyJobDone);
        rig.link.key_job(KeyJob::Store(Secret("k".into())));
        assert_eq!(rig.link.events().collect::<Vec<_>>(), [Event::Recording], "the first job's KeyJobDone would end the second");
    }
}
