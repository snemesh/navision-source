// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An app's terminal over a real keeper (`nova_term_view::Session`): the
//! reader thread starts a session, parses its output into the screen,
//! sends keys and sizes, wakes the window only for new output, and the
//! session outlives the app's view of it.

use nova_term_view::{alacritty::Alacritty, keys, Ending, Session, Source, State};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const KEEPER: &str = env!("CARGO_BIN_EXE_nova-keeper");

fn dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-keep-embedded-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn shows(s: &Session, what: &str) {
    wait(&format!("{what:?} is on the screen"), || s.screen().view().rows.iter().any(|r| r.text().contains(what)));
}

#[test]
fn a_session_is_shown_typed_into_resized_and_kept() {
    let dir = dir("shown");
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let wake: nova_term_view::Wake = Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    });
    let script = "printf '\\033[32mready\\033[0m %s\\n' \"$(stty size)\"; while read l; do echo \"got:$l $(stty size)\"; done; exit 3";
    let source = Source::Start { exe: KEEPER.into(), dir: dir.clone(), owner: "brain:/tmp".into(), cwd: "/".into(), argv: vec!["sh".into(), "-c".into(), script.into()] };
    let s = Session::open(source, Box::new(Alacritty::new(60, 10)), 60, 10, wake.clone()).unwrap();
    shows(&s, "ready 10 60");
    assert_eq!(s.state(), State::Running);
    let id = s.id().expect("the keeper named it");
    s.send(keys::key(keys::Key::Char('h'), Default::default(), Some("h"), &s.screen().modes()));
    s.send(b"i\r".to_vec());
    shows(&s, "got:hi 10 60");
    s.resize(50, 8);
    s.send(b"x\r".to_vec());
    shows(&s, "got:x 8 50");
    assert_eq!(s.screen().size(), (50, 8));

    // Quiet programs wake nobody.
    s.take_dirty();
    let before = wakes.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(wakes.load(Ordering::Relaxed), before, "no output, no wake");
    assert!(!s.take_dirty());

    // The window closes: the session lives on in the keeper, and the next
    // window gets its screen back.
    drop(s);
    let again = Session::open(Source::Attach { dir: dir.clone(), id }, Box::new(Alacritty::new(50, 8)), 50, 8, wake).unwrap();
    shows(&again, "got:x 8 50");
    again.send(b"\x04".to_vec());
    wait("the program's end is told", || again.state() == State::Ended(Ending::Exited(3)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_flood_wakes_the_window_once_a_draw() {
    let dir = dir("flood");
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let source = Source::Start { exe: KEEPER.into(), dir: dir.clone(), owner: "brain:/tmp".into(), cwd: "/".into(), argv: vec!["sh".into(), "-c".into(), "seq 1 200000; echo done; sleep 1000".into()] };
    let s = Session::open(source, Box::new(Alacritty::new(80, 24)), 80, 24, Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    // Nobody draws: one wake, however much comes.
    shows(&s, "done");
    assert!(wakes.load(Ordering::Relaxed) <= 2, "{} wakes with no draw between", wakes.load(Ordering::Relaxed));
    assert_eq!(s.screen().view().rows.iter().filter(|r| r.text() == "200000").count(), 1);
    s.kill();
    wait("killed", || matches!(s.state(), State::Ended(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_keeper_that_cannot_start_it_says_why() {
    let dir = dir("fails");
    let source = Source::Start { exe: "/nonexistent/nova-keeper".into(), dir: dir.clone(), owner: "brain:/".into(), cwd: "/".into(), argv: Vec::new() };
    let s = Session::open(source, Box::new(Alacritty::new(80, 24)), 80, 24, Arc::new(|| {})).unwrap();
    wait("it ends", || matches!(s.state(), State::Ended(Ending::Lost(_))));
}
