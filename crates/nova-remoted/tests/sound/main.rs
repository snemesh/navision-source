// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's sound in-process (T3, T9): a client that names `PCM` in
//! `Peer::hears` gets an `Audio` stream of 20 ms chunks from the source of
//! `Options::sound`; a client that names nothing gets none, and no source
//! runs; the source stops when the client goes (Bye, a lost connection, a
//! takeover, the client closing the stream), a command's process included.
//!
//! The fake source gives bytes only when the test feeds them, so the order
//! of what arrives never rests on a sleep's rhythm; every wait has a
//! deadline.

mod harness;

use harness::*;
use nova_child::Program;
use nova_remote_link::Channel;
use nova_remote_protocol::{
    audio::{self, PCM},
    control::{Leave, ServerControl},
    scene::Lenient,
};
use nova_remoted::sound::Source;
use std::{path::Path, sync::atomic::Ordering, time::Duration};

// ----------------------------------------------------------------- tests

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_hears_gets_the_sound_chunk_by_chunk() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("hears", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    assert_eq!(fake.started(), 1, "one capture for the client");
    assert_eq!(fake.stopped(), 0);

    // On demand: each chunk is fed, then awaited; nothing can be dropped.
    for seq in 0..6 {
        assert!(tap.feed_through(seq));
        let (got, format, data) = chunk(&mut audio).await.expect("the stream ended early");
        assert_eq!(got, seq, "chunks in order, none dropped");
        check(got, format, &data);
    }

    // A burst far over the server's queue of 4: old chunks may be dropped
    // (Lagged), the stream goes on, and the newest one always arrives.
    let last = 60;
    assert!(tap.feed_through(last));
    let mut previous = 5;
    loop {
        let (seq, format, data) = chunk(&mut audio).await.expect("a burst ended the stream");
        assert!(seq > previous, "seq {seq} after {previous}: it must grow");
        check(seq, format, &data);
        previous = seq;
        if seq == last {
            break;
        }
    }

    // The session is all there while the sound plays.
    session.type_key(30).await;
    daemon.hear_key(30);
    assert_eq!(fake.stopped(), 0, "the sound plays while the client is here");

    let channels = session.bye().await;
    assert_eq!(channels.iter().filter(|c| **c == Channel::Audio).count(), 1, "one Audio stream: {channels:?}");
    eventually(Duration::from_secs(2), "the capture stops after a bye", || fake.stopped() == 1).await;
    assert_eq!(fake.started(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_hears_nothing_gets_no_sound_and_nothing_captures() {
    let (_tap, fake) = Tap::new();
    let daemon = Daemon::start("deaf", Source::Fake(fake.clone())).await;

    // An older client (no `hears`), then one that names only a format this
    // server does not know (a newer client's Opus).
    for (host, hears) in [("old-mac", vec![]), ("new-mac", vec![Lenient::Unknown])] {
        let (session, _) = daemon.connect(host, hears).await;
        session.type_key(31).await;
        daemon.hear_key(31);
        // Over the whole connection, up to its close, not just its start.
        let channels = session.bye().await;
        assert!(!channels.contains(&Channel::Audio), "{host}: an Audio stream to a client that did not ask: {channels:?}");
        daemon.hear_detached();
    }
    assert_eq!(fake.started(), 0, "no capture for a client that hears nothing");
    assert_eq!(fake.stopped(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sound_ending_closes_its_stream_and_the_session_lives() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("ends", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    assert!(tap.feed_through(2));
    for seq in 0..3 {
        let (got, format, data) = chunk(&mut audio).await.expect("the stream ended early");
        assert_eq!(got, seq);
        check(got, format, &data);
    }

    // The source has no more (pw-record exited): the stream is finished,
    // not reset, and nothing else ends.
    tap.end();
    assert_eq!(chunk(&mut audio).await, None, "the Audio stream is finished");
    session.type_key(32).await;
    daemon.hear_key(32);

    let channels = session.bye().await;
    assert_eq!(channels.iter().filter(|c| **c == Channel::Audio).count(), 1, "no second capture in this session: {channels:?}");
    assert_eq!(fake.started(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_stops_the_capture() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("lost", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    assert!(tap.feed_through(0));
    let (seq, format, data) = chunk(&mut audio).await.unwrap();
    check(seq, format, &data);

    // No bye: the connection is just gone.
    session.client.close().await;
    daemon.hear_detached();
    eventually(Duration::from_secs(2), "the capture stops when the connection is lost", || fake.stopped() == 1).await;
    assert_eq!(fake.started(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_stops_the_old_clients_capture() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("takeover", Source::Fake(fake.clone())).await;
    let (mut first, ticket) = daemon.connect("mac", pcm()).await;
    let mut audio = first.audio().await;
    assert!(tap.feed_through(0));
    chunk(&mut audio).await.unwrap();

    let mut second = daemon.take_over("mac2", ticket, pcm()).await;
    let bye = tokio::time::timeout(PATIENCE, first.client.control.1.next::<ServerControl>()).await.unwrap().unwrap();
    assert_eq!(bye, Some(ServerControl::Bye(Leave::TakenOver { by: "mac2".into() })));
    eventually(Duration::from_secs(2), "the old client's capture stops", || fake.stopped() == 1).await;

    // The new client has a capture of its own, from its first chunk.
    let mut audio2 = second.audio().await;
    assert_eq!(fake.started(), 2);
    assert_eq!(tap.opened.load(Ordering::SeqCst), 2);
    assert!(tap.feed_through(1));
    let (seq, format, data) = chunk(&mut audio2).await.unwrap();
    assert_eq!(seq, 0, "a new capture counts from 0");
    check(seq, format, &data);
    second.bye().await;
    eventually(Duration::from_secs(2), "the new client's capture stops", || fake.stopped() == 2).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_stops_hearing_stops_the_capture_and_keeps_the_session() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("stops", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    assert!(tap.feed_through(0));
    chunk(&mut audio).await.unwrap();

    // The client stops reading the stream (its device is gone): the server
    // learns it at its next write, so the source keeps being fed meanwhile.
    drop(audio);
    let mut seq = 0;
    eventually(PATIENCE, "the capture stops when the client closes its Audio stream", || {
        if fake.stopped() == 1 {
            return true;
        }
        seq += 1;
        // A closed source means the capture is already gone.
        tap.feed_through(seq);
        false
    })
    .await;

    // The session goes on.
    session.type_key(33).await;
    daemon.hear_key(33);
    let channels = session.bye().await;
    assert_eq!(channels.iter().filter(|c| **c == Channel::Audio).count(), 1, "{channels:?}");
    assert_eq!(fake.started(), 1, "no new capture in this session");
}

/// A command's process: pid of `cat` (the shell execs it), written where
/// the test reads it.
fn zeros(pidfile: &Path) -> Program {
    Program { path: "/bin/sh".into(), args: vec!["-c".into(), format!("echo $$ > '{}'; exec cat /dev/zero", pidfile.display()).into()] }
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    let err = std::io::Error::last_os_error();
    assert_eq!(err.raw_os_error(), Some(libc::ESRCH), "kill({pid}, 0): {err}");
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_source_runs_while_the_client_is_here_and_dies_after() {
    setup();
    let pidfile = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join("command.pid");
    let _ = std::fs::remove_file(&pidfile);
    let daemon = Daemon::start("command", Source::Command(zeros(&pidfile))).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    let (_, format, data) = chunk(&mut audio).await.expect("the command's sound");
    assert_eq!(format, PCM);
    assert_eq!(data.len(), CHUNK);
    assert!(data.iter().all(|b| *b == 0), "/dev/zero gives silence");

    let mut pid = None;
    eventually(Duration::from_secs(5), "the command wrote its pid", || {
        pid = std::fs::read_to_string(&pidfile).ok().and_then(|s| s.trim().parse::<i32>().ok());
        pid.is_some()
    })
    .await;
    let pid = pid.unwrap();
    assert!(alive(pid), "the command runs while the client is here");
    assert!(logged(tracing::Level::INFO, &[&pid.to_string()]), "the start of the capture is logged with its pid");
    session.type_key(34).await;
    daemon.hear_key(34);
    assert!(alive(pid), "the command still runs while the session lives");

    // Dead and waited for: a zombie would still answer kill(pid, 0).
    session.bye().await;
    eventually(Duration::from_secs(2), "the command's process is gone after the client left", || !alive(pid)).await;
}

/// The pid a command wrote to `pidfile`, once it has.
async fn pid_in(pidfile: &Path) -> i32 {
    let mut pid = None;
    eventually(Duration::from_secs(5), "the command wrote its pid", || {
        pid = std::fs::read_to_string(pidfile).ok().and_then(|s| s.trim().parse::<i32>().ok());
        pid.is_some()
    })
    .await;
    pid.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_kills_the_commands_process() {
    setup();
    let pidfile = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join("command-lost.pid");
    let _ = std::fs::remove_file(&pidfile);
    let daemon = Daemon::start("command-lost", Source::Command(zeros(&pidfile))).await;
    let (mut session, _) = daemon.connect("mac", pcm()).await;
    let mut audio = session.audio().await;
    chunk(&mut audio).await.expect("the command's sound");
    let pid = pid_in(&pidfile).await;
    assert!(alive(pid), "the command runs while the client is here");

    // No bye: the connection is just gone.
    session.client.close().await;
    daemon.hear_detached();
    // Dead and waited for: a zombie would still answer kill(pid, 0).
    eventually(Duration::from_secs(2), "the command's process is gone after the connection was lost", || !alive(pid)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_kills_the_old_clients_command_and_starts_one_for_the_new() {
    setup();
    let pidfile = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join("command-takeover.pid");
    let _ = std::fs::remove_file(&pidfile);
    let daemon = Daemon::start("command-takeover", Source::Command(zeros(&pidfile))).await;
    let (mut first, ticket) = daemon.connect("mac", pcm()).await;
    let mut audio = first.audio().await;
    chunk(&mut audio).await.expect("the command's sound");
    let old = pid_in(&pidfile).await;
    assert!(alive(old), "the command runs while the first client is here");
    std::fs::remove_file(&pidfile).unwrap();

    let mut second = daemon.take_over("mac2", ticket, pcm()).await;
    let bye = tokio::time::timeout(PATIENCE, first.client.control.1.next::<ServerControl>()).await.unwrap().unwrap();
    assert_eq!(bye, Some(ServerControl::Bye(Leave::TakenOver { by: "mac2".into() })));
    eventually(Duration::from_secs(2), "the old client's command is gone after the takeover", || !alive(old)).await;

    // The new client has a process of its own.
    let mut audio2 = second.audio().await;
    chunk(&mut audio2).await.expect("the new client's sound");
    let new = pid_in(&pidfile).await;
    assert_ne!(new, old, "a new process for the new client");
    assert!(alive(new), "the new client's command runs");
    second.bye().await;
    eventually(Duration::from_secs(2), "the new client's command is gone after its bye", || !alive(new)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_that_does_not_start_leaves_the_session_without_sound() {
    let missing = "/nonexistent/nova-remoted-test-no-such-recorder";
    let daemon = Daemon::start("missing", Source::Command(Program { path: missing.into(), args: vec![] })).await;
    let (session, _) = daemon.connect("mac", pcm()).await;
    session.type_key(35).await;
    daemon.hear_key(35);
    let channels = session.bye().await;
    assert!(!channels.contains(&Channel::Audio), "no Audio stream without a capture: {channels:?}");
    assert!(logged(tracing::Level::WARN, &[missing]), "a capture that did not start is a warning naming the program");
}

// ------------------------------------------- the client's rate (T9)

/// 20 ms of stereo s16 at 44.1 kHz: 882 samples × 2 channels × 2 bytes.
const CHUNK_44K: usize = 3528;

/// What a Mac whose speaker plays only 44.1 kHz asks for.
const CD: audio::Format = audio::Format::Pcm16 { rate: 44_100, channels: 2 };

/// Six channels at 44.1 kHz: a format this server does not make.
const SIX: audio::Format = audio::Format::Pcm16 { rate: 44_100, channels: 6 };

/// Chunk `seq` arrived whole at 44.1 kHz, the pattern's chunk `seq`.
fn check_44k(seq: u64, format: audio::Format, data: &[u8]) {
    assert_eq!(format, CD, "chunk {seq} is in the format the client asked for");
    assert_eq!(data.len(), CHUNK_44K, "chunk {seq} is 20 ms at 44.1 kHz");
    assert!(data == pattern_of(seq, CHUNK_44K).as_slice(), "chunk {seq} is not the pattern's chunk {seq} of 3528 bytes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_at_44_1_khz_gets_chunks_of_its_rate() {
    let (tap, fake) = Tap::with_chunk(CHUNK_44K);
    let daemon = Daemon::start("cd", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", vec![Lenient::Known(CD)]).await;
    let mut audio = session.audio().await;
    assert_eq!(fake.started(), 1, "one capture for the client");

    for seq in 0..5 {
        assert!(tap.feed_through(seq));
        let (got, format, data) = chunk(&mut audio).await.expect("the stream ended early");
        assert_eq!(got, seq, "chunks in order, none dropped");
        check_44k(got, format, &data);
    }

    session.bye().await;
    eventually(Duration::from_secs(2), "the capture stops after a bye", || fake.stopped() == 1).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_at_44_1_khz_is_cut_into_its_chunks() {
    setup();
    let pidfile = std::env::temp_dir().join(format!("nova-remoted-sound-{}", std::process::id())).join("command-44k.pid");
    let _ = std::fs::remove_file(&pidfile);
    let daemon = Daemon::start("command-44k", Source::Command(zeros(&pidfile))).await;
    let (mut session, _) = daemon.connect("mac", vec![Lenient::Known(CD)]).await;
    let mut audio = session.audio().await;
    for _ in 0..3 {
        let (_, format, data) = chunk(&mut audio).await.expect("the command's sound");
        assert_eq!(format, CD);
        assert_eq!(data.len(), CHUNK_44K, "a command's pipe is cut by the picked format too");
    }
    session.bye().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_hears_only_six_channels_gets_no_sound_and_nothing_captures() {
    let (_tap, fake) = Tap::new();
    let daemon = Daemon::start("six", Source::Fake(fake.clone())).await;
    let (session, _) = daemon.connect("mac", vec![Lenient::Known(SIX)]).await;
    session.type_key(36).await;
    daemon.hear_key(36);
    let channels = session.bye().await;
    assert!(!channels.contains(&Channel::Audio), "an Audio stream in a format the client did not name: {channels:?}");
    assert_eq!(fake.started(), 0, "no capture for a format the server cannot make");
    assert_eq!(fake.stopped(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_format_the_server_can_make_is_the_one_sent() {
    // Six channels first: passed over; 44.1 kHz stereo next: taken, even
    // with PCM after it.
    let (tap, fake) = Tap::with_chunk(CHUNK_44K);
    let daemon = Daemon::start("first", Source::Fake(fake.clone())).await;
    let hears = vec![Lenient::Known(SIX), Lenient::Unknown, Lenient::Known(CD), Lenient::Known(PCM)];
    let (mut session, _) = daemon.connect("mac", hears).await;
    let mut audio = session.audio().await;
    assert!(tap.feed_through(1));
    for seq in 0..2 {
        let (got, format, data) = chunk(&mut audio).await.expect("the stream ended early");
        assert_eq!(got, seq);
        check_44k(got, format, &data);
    }
    let channels = session.bye().await;
    assert_eq!(channels.iter().filter(|c| **c == Channel::Audio).count(), 1, "one Audio stream, one format: {channels:?}");
    assert_eq!(fake.started(), 1, "one capture, not one per format");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pcm_after_a_format_the_server_cannot_make_is_48_khz_as_before() {
    let (tap, fake) = Tap::new();
    let daemon = Daemon::start("pcm-after-six", Source::Fake(fake.clone())).await;
    let (mut session, _) = daemon.connect("mac", vec![Lenient::Known(SIX), Lenient::Known(PCM)]).await;
    let mut audio = session.audio().await;
    assert!(tap.feed_through(2));
    for seq in 0..3 {
        let (got, format, data) = chunk(&mut audio).await.expect("the stream ended early");
        assert_eq!(got, seq);
        check(got, format, &data);
    }
    session.bye().await;
    assert_eq!(fake.started(), 1);
}
