// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service loop: every source on a thread of its own, requests routed to
//! the source of their domain, and what the sources report merged into one
//! state and written as lines. A burst of reports (the first reads, a drag of
//! the volume) goes out as one state.

use crate::source::{Job, Poke, Source, Tell, Update};
use nova_system::{
    wire::{Message, Request, PROTOCOL},
    Domain, SystemState,
};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

/// How long reports gather before they go out as one state.
const GATHER: Duration = Duration::from_millis(16);

/// What the threads tell the writer.
enum Out {
    /// Boxed: an update is the largest message by far.
    Update(Box<Update>),
    Applied { id: u64, error: Option<String> },
    /// The compositor closed stdin: the service ends.
    Done,
}

/// Serves until `input` ends. Domains without a source are reported missing.
pub fn serve(sources: Vec<Box<dyn Source>>, input: impl BufRead + Send + 'static, mut output: impl Write) {
    let (out, outbox) = mpsc::channel::<Out>();
    let mut state = SystemState::default();
    let mut routes: HashMap<Domain, Sender<Job>> = HashMap::new();
    for mut source in sources {
        let domain = source.domain();
        let (jobs, inbox) = mpsc::channel();
        routes.insert(domain, jobs.clone());
        let told = out.clone();
        source.tell(Tell::new(move |u| told.send(Out::Update(Box::new(u))).is_ok()));
        let out = out.clone();
        let spawned = std::thread::Builder::new().name(format!("{domain:?}").to_lowercase()).spawn(move || run(source, jobs, inbox, out));
        if let Err(err) = spawned {
            tracing::warn!(%err, ?domain, "cannot start a source");
            routes.remove(&domain);
        }
    }
    for domain in Domain::ALL.into_iter().filter(|d| !routes.contains_key(d)) {
        Update::missing(domain).put(&mut state);
    }
    let reader = std::thread::Builder::new().name("requests".into()).spawn(move || read(input, routes, out));
    if let Err(err) = reader {
        tracing::error!(%err, "cannot read requests");
        return;
    }
    if !nova_child::write_lines(&mut output, &[Message::Hello { protocol: PROTOCOL }]) {
        return;
    }
    let mut told = SystemState::default();
    // Parts no source keeps are known at once.
    if state != told {
        if !nova_child::write_lines(&mut output, &[Message::State { state: Box::new(state.clone()) }]) {
            return;
        }
        told = state.clone();
    }
    while let Ok(first) = outbox.recv() {
        let mut applied = Vec::new();
        let mut done = false;
        let mut take = |o: Out, state: &mut SystemState| match o {
            Out::Update(u) => u.put(state),
            Out::Applied { id, error } => applied.push(Message::Applied { id, error }),
            Out::Done => done = true,
        };
        take(first, &mut state);
        let until = Instant::now() + GATHER;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match outbox.recv_timeout(left) {
                Ok(o) => take(o, &mut state),
                Err(_) => break,
            }
        }
        // A change shows in the state before it is reported made.
        if state != told {
            if !nova_child::write_lines(&mut output, &[Message::State { state: Box::new(state.clone()) }]) {
                return;
            }
            told = state.clone();
        }
        for message in &applied {
            if !nova_child::write_lines(&mut output, std::slice::from_ref(message)) {
                return;
            }
        }
        if done {
            return;
        }
    }
}


/// Reads requests and hands each to its source; a change no source makes
/// fails at once.
fn read(input: impl BufRead, routes: HashMap<Domain, Sender<Job>>, out: Sender<Out>) {
    nova_child::read_requests(input, |Request::Set { id, change }| {
        let change = change.clamped();
        let routed = routes.get(&change.domain()).is_some_and(|jobs| jobs.send(Job::Set(id, change)).is_ok());
        if !routed {
            let _ = out.send(Out::Applied { id, error: Some("этого нет на компьютере".into()) });
        }
        true
    });
    let _ = out.send(Out::Done);
}

/// A source's thread: the first read, then a read whenever it is poked and a
/// change for each request, the changes of one slot that follow each other
/// made only once (the latest of a drag), in the order they were asked.
fn run(mut source: Box<dyn Source>, jobs: Sender<Job>, inbox: Receiver<Job>, out: Sender<Out>) {
    source.watch(Poke(jobs));
    let mut last = None;
    let report = |u: Update, last: &mut Option<Update>| {
        if last.as_ref() != Some(&u) {
            *last = Some(u.clone());
            let _ = out.send(Out::Update(Box::new(u)));
        }
    };
    report(source.read(), &mut last);
    while let Ok(first) = inbox.recv() {
        let mut poked = false;
        let mut changes: Vec<(Vec<u64>, nova_system::Change)> = Vec::new();
        for job in std::iter::once(first).chain(inbox.try_iter()) {
            match job {
                Job::Poke => poked = true,
                // Only the change right before it: merged into an earlier one, it
                // would be made before what was asked between them (a mute during
                // a drag would come after the drag's last volume, which unmutes).
                Job::Set(id, change) => match changes.last_mut().filter(|(_, c)| c.same_slot(&change)) {
                    Some(slot) => {
                        slot.0.push(id);
                        slot.1 = change;
                    }
                    None => changes.push((vec![id], change)),
                },
            }
        }
        let mut known = None;
        let mut answers = Vec::new();
        // The source may have told progress meanwhile: what it ends on goes out.
        if !changes.is_empty() {
            last = None;
        }
        for (ids, change) in changes {
            let error = match source.apply(change.clone()) {
                Ok(Some(update)) => {
                    known = Some(update);
                    None
                }
                Ok(None) => {
                    poked = true;
                    None
                }
                Err(err) => {
                    tracing::warn!(?change, %err, "a change failed");
                    poked = true;
                    Some(err)
                }
            };
            answers.push((ids, error));
        }
        match known {
            Some(update) if !poked => report(update, &mut last),
            _ => report(source.read(), &mut last),
        }
        for (ids, error) in answers {
            for id in ids {
                let _ = out.send(Out::Applied { id, error: error.clone() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{self, Shape};
    use nova_system::{Change, Part};
    use std::{
        io::BufReader,
        os::unix::net::UnixStream,
        sync::{Arc, Mutex},
    };

    /// Collects what the service writes.
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn messages(sink: &Sink) -> Vec<Message> {
        let bytes = sink.0.lock().unwrap().clone();
        bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_slice(l).unwrap()).collect()
    }

    /// Runs the fake service; `requests` go in once it said hello and
    /// reported; returns all it wrote when its input ended.
    fn session(sources: Vec<Box<dyn Source>>, requests: &[Request]) -> Vec<Message> {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let sink = Sink::default();
        let writer = sink.clone();
        let input = BufReader::new(theirs.try_clone().unwrap());
        let server = std::thread::spawn(move || serve(sources, input, writer));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !messages(&sink).iter().any(|m| matches!(m, Message::State { state } if state.known())) {
            assert!(Instant::now() < deadline, "no full state: {:?}", messages(&sink));
            std::thread::sleep(Duration::from_millis(5));
        }
        for r in requests {
            ours.write_all(&nova_child::encode(r)).unwrap();
        }
        let applied = |m: &[Message]| m.iter().filter(|m| matches!(m, Message::Applied { .. })).count();
        while applied(&messages(&sink)) < requests.len() {
            assert!(Instant::now() < deadline, "unanswered: {:?}", messages(&sink));
            std::thread::sleep(Duration::from_millis(5));
        }
        ours.shutdown(std::net::Shutdown::Write).unwrap();
        server.join().unwrap();
        drop(theirs);
        messages(&sink)
    }

    fn last_state(messages: &[Message]) -> SystemState {
        messages.iter().rev().find_map(|m| match m { Message::State { state } => Some((**state).clone()), _ => None }).unwrap()
    }

    #[test]
    fn hello_first_then_the_whole_state() {
        let got = session(fake::sources(Shape::Laptop), &[]);
        assert_eq!(got[0], Message::Hello { protocol: PROTOCOL });
        let state = last_state(&got);
        assert_eq!(state.wifi.ready().unwrap().network.as_deref(), Some("Nova Studio"));
        assert_eq!(state.sound.ready().unwrap().volume, 62);
    }

    #[test]
    fn a_change_shows_in_a_state_before_it_is_reported_made() {
        let got = session(fake::sources(Shape::Laptop), &[Request::Set { id: 1, change: Change::Brightness(30) }]);
        let state_at = got.iter().position(|m| matches!(m, Message::State { state } if state.brightness.ready().is_some_and(|b| b.percent == 30)));
        let applied_at = got.iter().position(|m| *m == Message::Applied { id: 1, error: None });
        assert!(state_at.unwrap() < applied_at.unwrap(), "{got:?}");
    }

    #[test]
    fn a_domain_without_a_source_is_missing_and_refuses_changes() {
        let sources: Vec<Box<dyn Source>> =
            fake::sources(Shape::Laptop).into_iter().filter(|s| s.domain() != Domain::Bluetooth).collect();
        let got = session(sources, &[Request::Set { id: 9, change: Change::Bluetooth(true) }]);
        assert_eq!(last_state(&got).bluetooth, Part::Missing);
        assert!(got.iter().any(|m| matches!(m, Message::Applied { id: 9, error: Some(_) })));
    }

    #[test]
    fn without_any_source_everything_is_missing_at_once() {
        let got = session(Vec::new(), &[]);
        assert!(last_state(&got).known());
        assert_eq!(last_state(&got).sound, Part::Missing);
    }

    #[test]
    fn a_removal_tells_its_progress_and_ends_with_nothing_under_way() {
        let package = nova_system::Package::new(nova_system::Origin::Apt, "broken-x");
        let got = session(fake::sources(Shape::Desktop), &[Request::Set { id: 4, change: Change::Remove(package.clone()) }]);
        let at = |m: &Message| match m {
            Message::State { state } => state.packages.ready().and_then(|p| p.removal.as_ref()).and_then(|r| r.percent),
            _ => None,
        };
        assert!(got.iter().any(|m| at(m) == Some(60)), "progress went out while the removal ran: {got:?}");
        assert!(got.iter().any(|m| matches!(m, Message::Applied { id: 4, error: Some(e) } if e.contains("broken-x"))));
        assert_eq!(last_state(&got).packages.ready().unwrap().removal, None, "a failed removal is no longer shown");
    }

    #[test]
    fn a_drag_is_made_once_and_every_step_is_answered() {
        let (source, made) = fake::Counting::new();
        let mut sources = fake::sources(Shape::Laptop);
        sources.retain(|s| s.domain() != Domain::Sound);
        sources.push(Box::new(source));
        let steps: Vec<Request> = (1..=20).map(|i| Request::Set { id: i, change: Change::Volume(i as u8 * 5) }).collect();
        let got = session(sources, &steps);
        assert_eq!(last_state(&got).sound.ready().unwrap().volume, 100);
        for id in 1..=20 {
            assert!(got.contains(&Message::Applied { id, error: None }), "step {id} unanswered");
        }
        let made = *made.lock().unwrap();
        assert!(made < 20, "the steps that queued up behind a slow change were made once: {made}");
    }

    /// Sound as `wpctl` makes it, one change at a time, slowly: a volume
    /// unmutes, a mute mutes.
    struct Wpctl {
        sound: nova_system::Sound,
        made: Arc<Mutex<Vec<Change>>>,
    }

    impl Source for Wpctl {
        fn domain(&self) -> Domain {
            Domain::Sound
        }
        fn read(&mut self) -> Update {
            Update::Sound(Part::Ready(self.sound.clone()))
        }
        fn watch(&mut self, _poke: crate::source::Poke) {}
        fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
            std::thread::sleep(Duration::from_millis(40)); // not a wait: a slow source, the changes behind it queue up
            self.made.lock().unwrap().push(change.clone());
            match change {
                Change::Volume(v) => (self.sound.volume, self.sound.muted) = (v, false),
                Change::Muted(m) => self.sound.muted = m,
                Change::VolumeStep(s) => self.sound.step(s),
                _ => {}
            }
            Ok(None)
        }
    }

    /// #2536: a slider dragged, the mute key pressed during the drag, the
    /// drag goes on. The control centre showed unmuted at the slider's last
    /// value; the service made the mute after the drag's last volume.
    #[test]
    fn a_change_between_two_of_a_slot_is_not_moved_after_them() {
        for (between, muted) in [(Change::Muted(true), false), (Change::VolumeStep(5), false)] {
            let made = Arc::new(Mutex::new(Vec::new()));
            let source = Wpctl { sound: nova_system::Sound { volume: 20, ..Default::default() }, made: made.clone() };
            let changes = [Change::Volume(30), Change::Volume(35), between, Change::Volume(40)];
            let requests: Vec<Request> = changes.iter().enumerate().map(|(i, c)| Request::Set { id: i as u64 + 1, change: c.clone() }).collect();
            let sound = last_state(&session(vec![Box::new(source)], &requests)).sound.ready().cloned().unwrap();
            // What the mirror showed: each change laid over the state in the order asked.
            let mut shown = SystemState { sound: Part::Ready(nova_system::Sound { volume: 20, ..Default::default() }), ..Default::default() };
            changes.iter().for_each(|c| shown.apply(c.clone()));
            let shown = shown.sound.ready().cloned().unwrap();
            assert_eq!((shown.volume, shown.muted), (40, muted), "what the mirror showed");
            assert_eq!((sound.volume, sound.muted), (40, muted), "the service made {:?}", made.lock().unwrap());
        }
    }
}
