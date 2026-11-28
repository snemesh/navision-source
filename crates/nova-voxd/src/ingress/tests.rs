// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session of the client's sound on a fake engine: frames in, words out,
//! gaps that close a phrase, and a window that does not grow.

use super::*;
use crate::stt::{
    fake::{self, Far, Sent},
    Heard as Said, Word,
};
use nova_voice::audio::FRAME_BYTES;
use std::time::Duration;

/// A guard against a hang, not a pace (#1212).
const WAIT: Duration = Duration::from_secs(60);

fn frame(value: u8) -> Vec<u8> {
    vec![value; FRAME_BYTES]
}

/// A session on a fake engine, utterances asked for, no pause of its own.
fn session() -> (Session, Far, mpsc::Receiver<Event>) {
    let (recognizer, far) = fake::FakeRecognizer::new(nova_voice::SttEngine::Soniox);
    let ear = Ear { recognizer: Arc::new(recognizer), keys: None };
    let (tx, events) = mpsc::channel();
    let options = SessionOptions { pause_after: None, utterances: true, source: nova_voice::Source::Client, ..SessionOptions::default() };
    (Session::start_with(tx, options, Ok(ear), Dictionary::default()), far, events)
}

/// What the engine was sent, up to and with the `n`th finalize or finish, audio joined per run.
fn sent_until(far: &mut Far, done: impl Fn(&Sent) -> bool) -> Vec<Sent> {
    let mut got: Vec<Sent> = Vec::new();
    loop {
        let sent = far.sent.blocking_recv().expect("the stream is open");
        let end = done(&sent);
        match (got.last_mut(), sent) {
            (Some(Sent::Audio(run)), Sent::Audio(more)) => run.extend(more),
            (_, Sent::Keepalive) => {}
            (_, sent) => got.push(sent),
        }
        if end {
            return got;
        }
    }
}

fn until(events: &mpsc::Receiver<Event>, done: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut got = Vec::new();
    loop {
        let event = events.recv_timeout(WAIT).expect("an event in time");
        let end = done(&event);
        got.push(event);
        if end {
            return got;
        }
    }
}

use std::sync::Arc;

#[test]
fn frames_from_the_client_end_in_the_final_text() {
    let (session, mut far, events) = session();
    for seq in 0..3 {
        session.feed(Ingress::Audio { seq, pcm: frame(seq as u8 + 1) });
    }
    session.stop();
    let sent = sent_until(&mut far, |s| *s == Sent::Finish);
    let audio = [frame(1), frame(2), frame(3)].concat();
    assert_eq!(sent, [Sent::Audio(audio), Sent::Finish], "every frame, in order, then the end");
    far.say(Said { words: vec![Word::plain("Привет")], finished: true, ..Said::default() });
    let got = until(&events, |e| *e == Event::Exited);
    assert!(got.contains(&Event::Recording), "{got:?}");
    assert!(got.contains(&Event::Final("Привет".into())), "{got:?}");
    assert!(!got.iter().any(|e| matches!(e, Event::Error(_))), "{got:?}");
}

#[test]
fn a_gap_closes_the_phrase_and_sound_is_never_spliced_across_it() {
    let (session, mut far, events) = session();
    session.feed(Ingress::Audio { seq: 0, pcm: frame(1) });
    session.feed(Ingress::Audio { seq: 1, pcm: frame(2) });
    session.feed(Ingress::Gap { seq: 2 });
    session.feed(Ingress::Audio { seq: 2, pcm: frame(3) });
    // A frame missing from the numbering is a gap too; a late one is dropped.
    session.feed(Ingress::Audio { seq: 5, pcm: frame(4) });
    session.feed(Ingress::Audio { seq: 4, pcm: frame(9) });
    let sent = sent_until(&mut far, |s| matches!(s, Sent::Audio(a) if a[0] == 4));
    assert_eq!(sent, [Sent::Audio([frame(1), frame(2)].concat()), Sent::Finalize, Sent::Audio(frame(3)), Sent::Finalize, Sent::Audio(frame(4))]);
    // The engine closes the phrase it was asked to: an utterance.
    far.say(Said { words: vec![Word::plain("Да.")], phrase_end: true, ..Said::default() });
    let got = until(&events, |e| matches!(e, Event::Utterance(_)));
    assert_eq!(got.last(), Some(&Event::Utterance("Да.".into())));
    session.stop();
    assert_eq!(sent_until(&mut far, |s| *s == Sent::Finish), [Sent::Finish], "the late frame never went");
    drop(session);
    let got = until(&events, |e| *e == Event::Exited);
    assert!(!got.iter().any(|e| matches!(e, Event::Final(_))), "dropped before its last words: {got:?}");
}

/// An engine whose stream takes the first sound and never returns.
struct Stuck;
struct StuckStream;

impl crate::stt::Recognizer for Stuck {
    fn caps(&self) -> &'static nova_voice::SttCaps {
        nova_voice::SttEngine::Soniox.caps()
    }
    fn open<'a>(&'a self, _: Option<String>, _: Hints) -> crate::speech::provider::Pending<'a, Box<dyn crate::stt::Stream>> {
        Box::pin(std::future::ready(Ok(Box::new(StuckStream) as Box<dyn crate::stt::Stream>)))
    }
}

impl crate::stt::Stream for StuckStream {
    fn audio<'a>(&'a mut self, _: &'a [u8]) -> crate::speech::provider::Pending<'a, ()> {
        Box::pin(std::future::pending())
    }
    fn keepalive(&mut self) -> crate::speech::provider::Pending<'_, ()> {
        crate::stt::done()
    }
    fn finalize(&mut self) -> crate::speech::provider::Pending<'_, ()> {
        crate::stt::done()
    }
    fn finish(&mut self) -> crate::speech::provider::Pending<'_, ()> {
        crate::stt::done()
    }
    fn next(&mut self) -> crate::speech::provider::Pending<'_, Said> {
        Box::pin(std::future::pending())
    }
}

#[test]
fn a_full_window_ends_the_session_with_an_error_not_a_longer_queue() {
    let (tx, events) = mpsc::channel();
    let options = SessionOptions { source: nova_voice::Source::Client, ..SessionOptions::default() };
    let session = Session::start_with(tx, options, Ok(Ear { recognizer: Arc::new(Stuck), keys: None }), Dictionary::default());
    until(&events, |e| *e == Event::Recording);
    // The first frame is taken and stuck in the engine; the window holds the next.
    for seq in 0..=(IN_WINDOW as u64 + 1) {
        session.feed(Ingress::Audio { seq, pcm: frame(1) });
    }
    let got = until(&events, |e| *e == Event::Exited);
    assert!(got.contains(&Event::Error(OVERFLOW.into())), "{got:?}");
    // Frames after it go nowhere and grow nothing.
    session.feed(Ingress::Audio { seq: 1000, pcm: frame(1) });
}

#[test]
fn a_frame_out_of_the_contract_ends_the_session() {
    let (session, _far, events) = session();
    session.feed(Ingress::Audio { seq: 0, pcm: vec![0; FRAME_BYTES + 2] });
    let got = until(&events, |e| *e == Event::Exited);
    assert!(got.iter().any(|e| matches!(e, Event::Error(why) if why.contains("не по договору"))), "{got:?}");
}

#[test]
fn no_engine_is_said_and_the_session_ends() {
    let (tx, events) = mpsc::channel();
    let _session = Session::start_with(tx, SessionOptions::default(), Err("OpenAI не подключён в этой сборке".into()), Dictionary::default());
    let got = until(&events, |e| *e == Event::Exited);
    assert_eq!(got, [Event::Error("OpenAI не подключён в этой сборке".into()), Event::Exited]);
}

#[tokio::test]
async fn stop_does_not_erase_an_overflow_before_the_engine_observes_it() {
    let (control, rx) = watch::channel(Control::Record);
    let (frames, _inbox) = tokio::sync::mpsc::channel(1);
    let session = Session { control, frames };

    session.feed(Ingress::Audio { seq: 0, pcm: frame(1) });
    session.feed(Ingress::Audio { seq: 1, pcm: frame(2) });
    session.stop();

    // The engine has not had a chance to read the watch channel yet.
    assert_eq!(*rx.borrow(), Control::Overflow);
    assert_eq!(ended(rx).await, Err(OVERFLOW.into()));
}
