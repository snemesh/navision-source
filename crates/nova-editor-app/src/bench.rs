// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How long the window's thread is busy with a big file: opening it,
//! each frame, a key, a page of scroll, finding. Not run by default
//! (`cargo test --release -p nova-editor-app bench -- --ignored
//! --nocapture`): it writes files of 100 MB and prints the times.

use crate::launch::Open;
use crate::ui::tests::{theme, Mono};
use crate::window::tests::{dir, settle, window};
use nova_app::{App, Cx, Event, Key, KeyEvent, Look, Mods};
use std::time::{Duration, Instant};

fn look(theme: &nova_theme::Theme) -> Look<'_> {
    Look { size: (1200.0, 800.0), theme, mode: nova_theme::Mode::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip: None }
}

fn timed(what: &str, f: impl FnOnce()) -> Duration {
    let t = Instant::now();
    f();
    let d = t.elapsed();
    println!("{what:<40} {:>9.1} ms", d.as_secs_f64() * 1000.0);
    d
}

fn key(w: &mut crate::window::EditorWindow, key: Key, mods: Mods) {
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods, text: None, repeat: false }));
}

fn run(name: &str, text: &str) {
    println!("— {name}: {} MB", text.len() >> 20);
    let d = dir(&format!("bench-{name}"));
    let file = d.join(format!("big.{name}"));
    std::fs::write(&file, text).unwrap();
    let theme = theme();
    let mut w = window(vec![Open { path: file, line: None }], vec![]);
    // The worker reads; the window's part is taking the answer.
    let until = Instant::now() + Duration::from_secs(60);
    while !w.ready_for_bench() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1));
    }
    timed("the read file taken (window's thread)", || w.wake(&mut Cx::default()));
    let rope = nova_text::Rope::from_str(text);
    let g = crate::wrap::Glyphs::new(7.0);
    timed("the rows laid out alone", || {
        crate::wrap::Wrap::build(&rope, 1, 900.0, &g);
    });
    let mut out = Vec::new();
    timed("first frame (lays out every line)", || w.draw(&look(&theme), &mut Mono, &mut out));
    let mut frames = Duration::ZERO;
    for _ in 0..10 {
        out.clear();
        frames += timed("frame", || w.draw(&look(&theme), &mut Mono, &mut out));
    }
    println!("{:<40} {:>9.1} ms", "a frame, on average", frames.as_secs_f64() * 100.0);
    key(&mut w, Key::End, Mods { ctrl: true, ..Default::default() });
    timed("⌘↓ to the end and a frame", || w.draw(&look(&theme), &mut Mono, &mut out));
    for c in ['a', 'b', 'c'] {
        timed("a letter typed and a frame", || {
            w.event(&mut Cx::default(), Event::Text(c.to_string()));
            out.clear();
            w.draw(&look(&theme), &mut Mono, &mut out);
        });
    }
    key(&mut w, Key::Home, Mods { ctrl: true, ..Default::default() });
    key(&mut w, Key::Right, Mods::default());
    for c in ['x', 'y'] {
        timed("a letter typed at the start and a frame", || {
            w.event(&mut Cx::default(), Event::Text(c.to_string()));
            out.clear();
            w.draw(&look(&theme), &mut Mono, &mut out);
        });
    }
    key(&mut w, Key::Home, Mods { ctrl: true, ..Default::default() });
    for _ in 0..3 {
        timed("Page Down and a frame", || {
            key(&mut w, Key::PageDown, Mods::default());
            out.clear();
            w.draw(&look(&theme), &mut Mono, &mut out);
        });
    }
    timed("scrolled far and a frame", || {
        w.event(&mut Cx::default(), Event::Scroll { dx: 0.0, dy: 1e7, pos: (600.0, 400.0), mods: Mods::default(), source: nova_app::ScrollSource::Continuous, time: 0, stop: false });
        out.clear();
        w.draw(&look(&theme), &mut Mono, &mut out);
    });
    timed("⌘A and a frame", || {
        key(&mut w, Key::Char('a'), Mods { ctrl: true, ..Default::default() });
        out.clear();
        w.draw(&look(&theme), &mut Mono, &mut out);
    });
    key(&mut w, Key::Right, Mods::default());
    timed("⌘F, «needle» and a frame", || {
        key(&mut w, Key::Char('f'), Mods { ctrl: true, ..Default::default() });
        w.event(&mut Cx::default(), Event::Text("needle".into()));
        out.clear();
        w.draw(&look(&theme), &mut Mono, &mut out);
    });
    timed("a frame while finding", || {
        out.clear();
        w.draw(&look(&theme), &mut Mono, &mut out);
    });
    timed("found (worker), taken and a frame", || {
        settle(&mut w);
        out.clear();
        w.draw(&look(&theme), &mut Mono, &mut out);
    });
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
#[ignore = "writes 200 MB and takes a while; run by hand with --release"]
fn bench_big_files() {
    let line = "    let value = compute(alpha, beta) + 42; // a comment about it\n";
    let lines: String = line.repeat((100 << 20) / line.len());
    run("rs", &lines);
    let one: String = "{\"key\": [1, 2, 3], \"name\": \"value\"},".repeat((100 << 20) / 37);
    run("json", &format!("[{one}]\n"));
}
