// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The transport end to end: the compositor's `Link` drives the real
//! `nova-voxd` binary in `--fake` mode (scripted sessions, in-memory keyring:
//! no microphone, network or keyring), waiting on its pipe with poll(2) the
//! way the compositor's event loop does.

use nova_voice::{link, Event, Heard, KeyJob, KeyOf, Link, Order, Program, Remote, Secret, SessionOptions, Voice, Watch};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Write},
    os::fd::AsRawFd,
    process::{Command, Stdio},
    rc::Rc,
    time::{Duration, Instant},
};

fn fake() -> Program {
    Program { path: env!("CARGO_BIN_EXE_nova-voxd").into(), args: vec!["--fake".into()] }
}

struct Rig {
    link: Link,
    pipes: Rc<RefCell<Vec<Watch>>>,
}

impl Rig {
    fn new() -> Self {
        let pipes = Rc::new(RefCell::new(Vec::new()));
        let watched = pipes.clone();
        let link = Link::new(fake(), move |w| {
            watched.borrow_mut().push(w);
            true
        });
        Self { link, pipes }
    }

    /// One turn of an event loop: sleeps until a pipe is readable (or
    /// `timeout`), then takes in what arrived.
    fn wake(&mut self, timeout: Duration) -> Vec<Event> {
        let mut fds: Vec<libc::pollfd> = self
            .pipes
            .borrow()
            .iter()
            .map(|w| libc::pollfd { fd: w.lines.as_raw_fd(), events: libc::POLLIN, revents: 0 })
            .collect();
        if fds.is_empty() {
            std::thread::sleep(timeout);
        } else {
            // SAFETY: `fds` is a live array of pollfd of the length given.
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout.as_millis() as libc::c_int) };
        }
        let link = &mut self.link;
        self.pipes.borrow_mut().retain(|w| link.readable(w.generation, &w.lines));
        self.link.tick(Instant::now());
        self.link.events().collect()
    }

    fn until(&mut self, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut got = Vec::new();
        while !done(&got) {
            assert!(Instant::now() < deadline, "timed out with {got:?}");
            got.extend(self.wake(Duration::from_millis(20)));
        }
        got
    }

    /// Everything that arrives within `window`.
    fn during(&mut self, window: Duration) -> Vec<Event> {
        let end = Instant::now() + window;
        let mut got = Vec::new();
        while Instant::now() < end {
            got.extend(self.wake(end.saturating_duration_since(Instant::now()).min(Duration::from_millis(20))));
        }
        got
    }
}

fn has(event: Event) -> impl Fn(&[Event]) -> bool {
    move |events| events.contains(&event)
}

fn heard(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::Hypothesis { .. }))
}

fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')),
    }
}

fn wait_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gone(pid) {
        assert!(Instant::now() < deadline, "nova-voxd {pid} still running");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn signal(pid: u32, signal: libc::c_int) {
    // SAFETY: a signal to a child of this test that is still running.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, signal) }, 0);
}

/// What a window's [`Remote`] hears until `done` holds, sleeping on its waker.
fn heard_until(remote: &Remote, rang: &std::sync::mpsc::Receiver<()>, done: impl Fn(&[Heard]) -> bool) -> Vec<Heard> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut got = Vec::new();
    loop {
        got.extend(remote.heard());
        if done(&got) {
            return got;
        }
        assert!(Instant::now() < deadline, "timed out with {got:?}");
        let _ = rang.recv_timeout(Duration::from_millis(100));
    }
}

fn remote() -> (Remote, std::sync::mpsc::Receiver<()>) {
    let (ring, rang) = std::sync::mpsc::channel();
    let ring = std::sync::Mutex::new(ring);
    (Remote::new(fake(), move || { let _ = ring.lock().unwrap().send(()); }).unwrap(), rang)
}

#[test]
fn a_conversation_through_a_window_remote() {
    let (mut remote, rang) = remote();
    // Phrases come as utterances while the session goes on.
    remote.send(Order::Start(SessionOptions { utterances: true, ..Default::default() }));
    let got = heard_until(&remote, &rang, |h| h.iter().any(|h| matches!(h, Heard::Session(Event::Utterance(_)))));
    let phrase = got.iter().find_map(|h| if let Heard::Session(Event::Utterance(p)) = h { Some(p.clone()) } else { None });
    assert_eq!(phrase.as_deref(), Some("Проверка связи раз"));
    remote.send(Order::Cancel);
    // The answer is read in order; a hushed piece goes quiet, a failing one says why.
    let first = remote.speak("Первое предложение ответа.".into(), Voice::default());
    let second = remote.speak(format!("Второе, которое прервут на полуслове: {}", "очень ".repeat(60)), Voice::default());
    let third = remote.speak("сбой".into(), Voice::default());
    // Each piece's events keep their order; across pieces they may interleave.
    let mut all = heard_until(&remote, &rang, |h| h.contains(&Heard::Speech(second, Event::Speaking)) && h.contains(&Heard::Speech(first, Event::Spoken)));
    let of = |all: &[Heard], wanted: u64| all.iter().filter_map(|h| if let Heard::Speech(id, e) = h { (*id == wanted).then(|| e.clone()) } else { None }).collect::<Vec<_>>();
    assert_eq!(of(&all, first), [Event::Speaking, Event::Spoken], "{all:?}");
    remote.send(Order::Hush(second));
    all.extend(heard_until(&remote, &rang, |h| h.iter().any(|h| matches!(h, Heard::Speech(id, Event::Failed(_)) if *id == third))));
    assert_eq!(of(&all, second), [Event::Speaking], "nothing more of the hushed: {all:?}");
    assert_eq!(of(&all, third), [Event::Failed("Голос не прислал звука".into())]);
    // A provider's key is a key of its own.
    remote.send(Order::KeyJob(KeyJob::Store(Secret("sk-tts".into())), KeyOf::OpenAi));
    heard_until(&remote, &rang, |h| h.contains(&Heard::Key(Event::KeyJobDone)));
    remote.send(Order::KeyJob(KeyJob::Check, KeyOf::Soniox));
    let got = heard_until(&remote, &rang, |h| h.contains(&Heard::Key(Event::KeyJobDone)));
    let missing = Heard::Key(Event::MissingKey("Добавьте или разблокируйте ключ Soniox".into()));
    assert!(got.contains(&missing), "Soniox's key is apart: {got:?}");
}

impl Rig {
    /// Speech events until `done` holds for them.
    fn spoken_until(&mut self, done: impl Fn(&[(u64, Event)]) -> bool) -> Vec<(u64, Event)> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut got: Vec<(u64, Event)> = Vec::new();
        while !done(&got) {
            assert!(Instant::now() < deadline, "timed out with {got:?}");
            self.wake(Duration::from_millis(20));
            got.extend(self.link.speech_events());
        }
        got
    }
}

#[test]
fn speech_by_priority_open_pieces_and_voices_through_the_real_service() {
    use nova_voice::Priority;
    let mut rig = Rig::new();
    // A long notification plays; a conversation's open answer cuts it off
    // and is heard while its text still comes.
    let long = rig.link.say("уведомление ".repeat(60), Voice::default(), Priority::Notification, false);
    rig.spoken_until(|e| e.contains(&(long, Event::Speaking)));
    let answer = rig.link.say("Сейчас".into(), Voice::default(), Priority::Conversation, true);
    // Each speech's events come through a thread of their own: the cut and
    // the answer's sound may arrive in either order.
    let got = rig.spoken_until(|e| e.contains(&(answer, Event::Speaking)) && e.iter().any(|(id, _)| *id == long));
    assert!(got.contains(&(long, Event::Cut)), "{got:?}");
    rig.link.append(answer, " посмотрю.".into(), false);
    rig.spoken_until(|e| e.contains(&(answer, Event::Spoken)));
    // A failure is said; the list of voices comes by its id.
    let failed = rig.link.say("сбой".into(), Voice::default(), Priority::Normal, false);
    let got = rig.spoken_until(|e| e.iter().any(|(id, e)| *id == failed && matches!(e, Event::Failed(_))));
    assert!(!got.iter().any(|(id, e)| *id == failed && *e == Event::Speaking));
    let list = rig.link.voices(Voice { provider: nova_voice::Provider::OpenAi, ..Voice::default() });
    let got = rig.spoken_until(|e| e.iter().any(|(id, _)| *id == list));
    assert!(matches!(&got[..], [(id, Event::Voices(v))] if *id == list && v.iter().any(|v| v.id == "marin")), "{got:?}");
    // Soniox lists its voices with its key, which this keyring lacks.
    let list = rig.link.voices(Voice::default());
    let got = rig.spoken_until(|e| e.iter().any(|(id, _)| *id == list));
    assert!(matches!(&got[..], [(_, Event::Failed(why))] if why.contains("Soniox")), "{got:?}");
    assert!(rig.link.idle(), "nothing more to do");
}

#[test]
fn dictation_round_trip() {
    let mut rig = Rig::new();
    rig.link.start(SessionOptions::default());
    let mut events = rig.until(heard);
    assert_eq!(events[0], Event::Recording);
    assert!(events.iter().any(|e| matches!(e, Event::Level(l) if (0.0..=1.0).contains(l))));
    rig.link.stop();
    events.extend(rig.until(has(Event::Exited)));
    let finalizing = events.iter().position(|e| *e == Event::Finalizing).expect("finalizing");
    let final_at = events.iter().position(|e| matches!(e, Event::Final(_))).expect("final");
    assert!(finalizing < final_at && final_at < events.len() - 1, "{events:?}");
    assert_eq!(events.last(), Some(&Event::Exited));
    let Event::Final(text) = &events[final_at] else { unreachable!() };
    assert!(text.starts_with("Проверка"), "{text}");
    assert!(!rig.link.session_active());
    // Nothing follows Exited.
    assert!(rig.during(Duration::from_millis(100)).is_empty());
}

#[test]
fn levels_arrive_as_they_happen() {
    let mut rig = Rig::new();
    rig.link.start(SessionOptions::default());
    rig.until(has(Event::Recording));
    let mut levels = 0;
    let mut wakes_with_levels = 0;
    let mut arrivals = Vec::new();
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        let got = rig.wake(Duration::from_millis(50));
        let n = got.iter().filter(|e| matches!(e, Event::Level(_))).count();
        if n > 0 {
            levels += n;
            wakes_with_levels += 1;
            arrivals.push(Instant::now());
        }
    }
    rig.link.cancel();
    // The fake speaks every 16 ms: about 60 levels a second.
    assert!(levels >= 30, "only {levels} levels in a second");
    // Each level is flushed on its own, not held back and sent in batches.
    assert!(wakes_with_levels * 3 >= levels, "{levels} levels in {wakes_with_levels} wake-ups");
    let worst = arrivals.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(worst < Duration::from_millis(250), "a {worst:?} gap between levels");
}

#[test]
fn cancel_is_silent_and_the_next_session_is_clean() {
    let mut rig = Rig::new();
    rig.link.start(SessionOptions::default());
    rig.until(heard);
    let pid = rig.link.pid();
    rig.link.cancel();
    assert!(!rig.link.session_active());
    // Not even Exited of the cancelled session comes through.
    let late = rig.during(Duration::from_millis(200));
    assert!(late.is_empty(), "{late:?}");
    rig.link.start(SessionOptions::default());
    assert_eq!(rig.link.pid(), pid, "the same service serves the next session");
    let events = rig.until(has(Event::Recording));
    assert_eq!(events, [Event::Recording]);
    rig.link.stop();
    let events = rig.until(has(Event::Exited));
    assert!(events.iter().any(|e| matches!(e, Event::Final(_))), "{events:?}");
}

#[test]
fn key_jobs_round_trip() {
    let mut rig = Rig::new();
    let job = |rig: &mut Rig, job: KeyJob| {
        rig.link.key_job(job);
        rig.until(has(Event::KeyJobDone))
    };
    let missing = Event::MissingKey("Добавьте или разблокируйте ключ Soniox".into());
    let ready = Event::KeyReady("Ключ сохранён".into());
    assert_eq!(job(&mut rig, KeyJob::Check), [missing.clone(), Event::KeyJobDone]);
    assert_eq!(job(&mut rig, KeyJob::Store(Secret("sk-test-123".into()))), [ready.clone(), Event::KeyJobDone]);
    assert_eq!(job(&mut rig, KeyJob::Check), [ready, Event::KeyJobDone]);
    assert_eq!(job(&mut rig, KeyJob::Store(Secret("ключ".into()))), [Event::Error("Некорректный ключ Soniox".into()), Event::KeyJobDone]);
    assert_eq!(job(&mut rig, KeyJob::Delete), [Event::MissingKey("Ключ удалён".into()), Event::KeyJobDone]);
    assert_eq!(job(&mut rig, KeyJob::Check), [missing, Event::KeyJobDone]);
}

#[test]
fn killed_service_is_an_error_and_is_restarted() {
    let mut rig = Rig::new();
    rig.link.start(SessionOptions::default());
    rig.until(heard);
    let first = rig.link.pid().unwrap();
    signal(first, libc::SIGKILL);
    let events = rig.until(has(Event::Exited));
    assert_eq!(&events[events.len() - 2..], [Event::Error(link::DIED.into()), Event::Exited]);
    assert!(!events.iter().any(|e| matches!(e, Event::Final(_))));
    assert!(!rig.link.session_active());
    assert_eq!(rig.link.pid(), None);
    assert!(rig.pipes.borrow().is_empty(), "the dead service's pipe is still watched");
    wait_gone(first);
    // The next dictation starts a new service and works.
    rig.link.start(SessionOptions::default());
    let second = rig.link.pid().unwrap();
    assert_ne!(first, second);
    rig.until(heard);
    rig.link.stop();
    let events = rig.until(has(Event::Exited));
    assert!(events.iter().any(|e| matches!(e, Event::Final(t) if t.starts_with("Проверка"))), "{events:?}");
}

#[test]
fn a_stopped_service_never_blocks_and_is_replaced() {
    let mut rig = Rig::new();
    rig.link.set_ack_timeout(Duration::from_millis(300));
    rig.link.start(SessionOptions::default());
    rig.until(has(Event::Recording));
    let pid = rig.link.pid().unwrap();
    signal(pid, libc::SIGSTOP);
    // Far more than a pipe holds goes to a service that reads nothing: the
    // caller never waits for it.
    let calls = Instant::now();
    rig.link.stop();
    let key = Secret("k".repeat(4000));
    for _ in 0..100 {
        rig.link.key_job(KeyJob::Store(key.clone()));
    }
    assert!(calls.elapsed() < Duration::from_millis(500), "requests took {:?}", calls.elapsed());
    assert!(rig.link.waiting());
    let events = rig.until(|e| e.contains(&Event::KeyJobDone) && e.contains(&Event::Exited));
    let tail: Vec<_> = events.into_iter().filter(|e| !matches!(e, Event::Level(_) | Event::Hypothesis { .. })).collect();
    assert_eq!(
        tail,
        [Event::Error(link::SILENT.into()), Event::Exited, Event::Error(link::SILENT.into()), Event::KeyJobDone]
    );
    wait_gone(pid);
    // A fresh service answers again.
    rig.link.key_job(KeyJob::Check);
    assert_ne!(rig.link.pid(), Some(pid));
    let events = rig.until(has(Event::KeyJobDone));
    assert_eq!(events, [Event::MissingKey("Добавьте или разблокируйте ключ Soniox".into()), Event::KeyJobDone]);
}

#[test]
fn service_exits_when_its_requests_end() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nova-voxd"))
        .arg("--fake")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), r#"{"kind":"hello","protocol":11}"#);
    stdin.write_all(b"{\"op\":\"start\",\"id\":1,\"options\":{\"pause_after_ms\":null,\"keepalive_ms\":10000,\"quiet_peak\":600}}\n").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), r#"{"kind":"ack","id":1}"#);
    assert_eq!(lines.next().unwrap().unwrap(), r#"{"kind":"event","id":1,"event":"recording"}"#);
    // NovaOS closes the pipe (or exits): the service ends, and with it the session.
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "nova-voxd kept running after its stdin closed");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "{status}");
}

const PARENT: &str = "NOVA_VOXD_TEST_PARENT";

/// Run by `service_dies_with_its_parent` in a process of its own: starts a
/// service, reports its pid and waits to be killed.
#[test]
#[ignore = "helper of service_dies_with_its_parent"]
fn parent_of_a_service() {
    if std::env::var_os(PARENT).is_none() {
        return;
    }
    let mut rig = Rig::new();
    rig.link.start(SessionOptions::default());
    rig.until(has(Event::Recording));
    println!("service pid {}", rig.link.pid().unwrap());
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(30));
}

#[test]
fn service_dies_with_its_parent() {
    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "parent_of_a_service", "--ignored", "--nocapture", "--test-threads=1"])
        .env(PARENT, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid: u32 = BufReader::new(parent.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        // libtest prints the test's name on the same line first.
        .find_map(|line| line.split_once("service pid ").map(|(_, pid)| pid.trim().parse().unwrap()))
        .expect("the parent reports its service");
    assert!(!gone(pid));
    // NovaOS is killed outright: no chance to stop its service.
    parent.kill().unwrap();
    parent.wait().unwrap();
    wait_gone(pid);
}

/// The phone's voice as `nova-agentd` will drive it: the session hears the
/// client's frames (a gap closes a phrase), a speech comes back as chunks.
#[test]
fn sound_from_and_to_the_client_through_the_real_service() {
    use nova_voice::{audio::FRAME_BYTES, Priority, Sink, Source};
    let mut rig = Rig::new();
    rig.link.start(SessionOptions { pause_after: None, utterances: true, source: Source::Client, ..Default::default() });
    for seq in 0..10 {
        rig.link.audio(seq, vec![1; FRAME_BYTES]);
    }
    rig.link.discontinuity(10);
    let got = rig.until(|e| e.iter().any(|e| matches!(e, Event::Utterance(_))));
    assert!(got.contains(&Event::Utterance("Фраза 1: 200 мс.".into())), "ten frames of 20 ms, closed by the gap: {got:?}");
    for seq in 10..15 {
        rig.link.audio(seq, vec![1; FRAME_BYTES]);
    }
    rig.link.stop();
    let got = rig.until(has(Event::Exited));
    assert!(got.contains(&Event::Final("Фраза 2: 100 мс. ".into())), "the rest at Stop: {got:?}");
    // A speech to the client: chunks in a row, its spans, then spoken.
    let text = "проверка ".repeat(10);
    let id = rig.link.say_to(text.clone(), Voice::default(), Priority::Normal, false, Sink::Client);
    let got = rig.spoken_until(|e| e.contains(&(id, Event::Spoken)));
    let events: Vec<&Event> = got.iter().filter(|(of, _)| *of == id).map(|(_, e)| e).collect();
    assert_eq!(events.first(), Some(&&Event::Speaking), "{events:?}");
    let chunks: Vec<_> = events.iter().filter_map(|e| if let Event::Chunk(c) = e { Some(c) } else { None }).collect();
    assert!(chunks.len() >= 2, "{events:?}");
    assert!(chunks.iter().enumerate().all(|(i, c)| c.chunk as usize == i), "numbered in a row");
    let samples: u64 = chunks.iter().map(|c| c.pcm.len() as u64).sum();
    let spans: Vec<_> = events.iter().filter_map(|e| if let Event::Spans(s) = e { Some(s.clone()) } else { None }).flatten().collect();
    assert_eq!(spans.last().map(|s| (s.chars as usize, s.sample)), Some((text.chars().count(), samples)), "all of the text by the last sample");
    assert!(rig.link.idle(), "nothing more to do");
}
