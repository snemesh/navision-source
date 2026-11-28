// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of Редактор's `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the scroller, T18) must leave every list as it was, bit
//! for bit. `NOVA_PRINTS_WRITE=1 cargo test -p nova-editor-app prints`
//! rewrites the etalon after a change meant to show.
//!
//! The window opens files of a folder of the test's own and is driven as
//! a person would, through [`App`]; its workers (reading, highlighting,
//! finding) are waited for with the window's own test helper. Frames are
//! those of [`Frames`]: a message timed by the wall clock is gone by then,
//! and nothing blinks.

use crate::launch::Open;
use crate::window::tests::{settle, window};
use crate::window::EditorWindow;
use nova_app::prints::{print, Frames};
use nova_app::{App, Cx, Event, Key, KeyEvent, Mode, Mods, Prim};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The files' names are drawn: one folder, one window at a time.
static ONE: Mutex<()> = Mutex::new(());

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

/// «проект»: a Rust file longer than the window and a note.
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join("nova-editor-prints").join("проект");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut code = String::from("//! Счёт строк.\n\nuse std::collections::HashMap;\n\n");
    for i in 0..60 {
        code.push_str(&format!("/// Шаг {i}.\nfn step_{i}(map: &mut HashMap<u32, String>) -> usize {{\n"));
        code.push_str(&format!("    map.insert({i}, \"шаг {i}\".to_string());\n    map.len() * {i}\n}}\n\n"));
    }
    std::fs::write(dir.join("main.rs"), code).unwrap();
    std::fs::write(dir.join("заметки.md"), "# Заметки\n\n- первое\n- второе\n").unwrap();
    dir
}

/// A frame asks the workers for what it lacks: frames, each followed by
/// their answers, until a frame changes nothing more and nothing moves;
/// that frame.
fn quiet(w: &mut EditorWindow, f: &mut Frames) -> Vec<Prim> {
    let mut last = f.frame(w, 16);
    for _ in 0..600 {
        settle(w);
        let prims = f.frame(w, 16);
        if !w.animating() && print(&prims) == print(&last) {
            return prims;
        }
        last = prims;
    }
    panic!("the window never comes to rest");
}

fn key(w: &mut EditorWindow, key: Key, mods: Mods, text: Option<&str>) {
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods, text: text.map(str::to_owned), repeat: false }));
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = folder();
    let mut out = Vec::new();
    let mut w = window(vec![Open { path: dir.join("main.rs"), line: None }], vec![]);
    let mut f = Frames::new((960.0, 680.0), None);
    w.event(&mut Cx::default(), Event::Focus(true));

    out.push(("покой", quiet(&mut w, &mut f)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", quiet(&mut w, &mut f)));
    f.mode = Mode::Light;
    quiet(&mut w, &mut f);

    f.wheel(&mut w, (480.0, 340.0), 0.0, 60.0);
    f.wheel(&mut w, (480.0, 340.0), 0.0, 60.0);
    out.push(("после прокрутки", quiet(&mut w, &mut f)));

    // Typed at the caret, which the view follows back to.
    w.event(&mut Cx::default(), Event::Text("// новая строка\n".into()));
    out.push(("набран текст", quiet(&mut w, &mut f)));

    let shift = Mods { shift: true, ..Mods::default() };
    for _ in 0..3 {
        key(&mut w, Key::Down, shift, None);
    }
    out.push(("выделение", quiet(&mut w, &mut f)));

    // ⌘F and a word: the bar and what it found.
    key(&mut w, Key::Char('f'), Mods { ctrl: true, ..Mods::default() }, Some("f"));
    w.event(&mut Cx::default(), Event::Text("map".into()));
    out.push(("поиск", quiet(&mut w, &mut f)));
    key(&mut w, Key::Escape, Mods::default(), None);

    // A second file: two tabs.
    w.remote(&mut Cx::default(), vec![dir.join("заметки.md").to_string_lossy().into_owned()]);
    out.push(("две вкладки", quiet(&mut w, &mut f)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), the editor holds no text pulled
// past its edge (the Mac moves it); each glass the Mac may press is
// pressed here too, at the same place.

/// «main.rs» drawn remotely, at rest, and the folder.
fn remote() -> (EditorWindow, Frames, PathBuf) {
    let dir = folder();
    let mut w = window(vec![Open { path: dir.join("main.rs"), line: None }], vec![]);
    let mut f = Frames::new((960.0, 680.0), None);
    f.remote = true;
    w.event(&mut Cx::default(), Event::Focus(true));
    quiet(&mut w, &mut f);
    (w, f, dir)
}

#[test]
fn remote_rest_presses() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, dir) = remote();
    w.remote(&mut Cx::default(), vec![dir.join("заметки.md").to_string_lossy().into_owned()]);
    let two = quiet(&mut w, &mut f);
    f.assert_presses_local(&mut w, &two, "Редактор, две вкладки");
}

#[test]
fn remote_rest_stretch() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    f.assert_no_stretch(&mut w, (480.0, 340.0), -90.0, "Редактор: текст у верха");
}
