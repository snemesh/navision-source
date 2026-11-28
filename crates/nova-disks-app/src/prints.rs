// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of «Диски»' `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the plates, T19; the scroller, T18) must leave every list
//! as it was, bit for bit. `NOVA_PRINTS_WRITE=1 cargo test -p
//! nova-disks-app prints` rewrites the etalon after a change meant to show.
//!
//! The window is the one the app makes, over the fake server's disks
//! (`nova_disks::fake`), and is driven as a person would, through [`App`]
//! and the controls screen readers see, on the frames of [`Frames`]. What
//! its threads answer comes back through the waker; a frame is taken once
//! that is quiet.

use crate::window::DisksWindow;
use nova_app::access::{Node, Role};
use nova_app::prints::Frames;
use nova_app::{App, Mode, Prim};
use nova_disks::fake::Fake;
use std::path::Path;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

fn shown(size: (f32, f32)) -> (DisksWindow, Frames) {
    let f = Frames::new(size, None);
    let wake = f.waker();
    (DisksWindow::new(Box::new(Fake::new()), move || wake()), f)
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let mut out = Vec::new();
    let (mut w, mut f) = shown((1140.0, 678.0));
    out.push(("покой", f.quiet(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.quiet(&mut w)));
    f.mode = Mode::Light;
    f.quiet(&mut w);

    // The second drive of the list.
    let drawn = f.frame(&mut w, 16);
    let rows: Vec<(f32, f32)> = w.access(&drawn).iter().filter(|n| n.role == Role::ListItem && n.key.starts_with("Row")).map(Node::centre).collect();
    assert!(rows.len() >= 2, "the fake server has drives");
    f.click(&mut w, rows[1]);
    out.push(("другой диск", f.quiet(&mut w)));

    // «Действия с диском» held down, then let go over it: its menu.
    let actions = f.node(&mut w, |n| n.role == Role::Button && n.label == "Действия с диском").centre();
    f.hold(&mut w, actions);
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    f.let_go(&mut w, actions);
    out.push(("меню", f.quiet(&mut w)));

    // «Форматировать…» of the menu: the sheet with its choices.
    let format = f.node(&mut w, |n| n.label.starts_with("Форматировать")).centre();
    f.click(&mut w, format);
    out.push(("лист форматирования", f.quiet(&mut w)));
    let other = f.node(&mut w, |n| n.role == Role::Radio && !n.selected && n.key.starts_with("Choose(Fs")).centre();
    f.click(&mut w, other);
    f.frame(&mut w, 16);
    out.push(("сегмент в пути", f.frame(&mut w, 90)));
    out.push(("выбранный сегмент", f.quiet(&mut w)));

    // The window shorter than its drives: the wheel over the list.
    let (mut w, mut f) = shown((1140.0, 420.0));
    f.quiet(&mut w);
    f.wheel(&mut w, (700.0, 300.0), 0.0, 60.0);
    f.wheel(&mut w, (700.0, 300.0), 0.0, 60.0);
    out.push(("после прокрутки", f.quiet(&mut w)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), «Диски» hold no button pressed, no
// segment's plate on its way and no list pulled past its edge (the Mac
// moves them); each glass the Mac may press is pressed here too, at the
// same place.

/// The window drawn remotely, at rest.
fn remote(size: (f32, f32)) -> (DisksWindow, Frames, Vec<Prim>) {
    let (mut w, mut f) = shown(size);
    f.remote = true;
    let rest = f.quiet(&mut w);
    (w, f, rest)
}

/// The second drive, its menu, «Форматировать…»: the sheet at rest.
fn format_sheet(w: &mut DisksWindow, f: &mut Frames) -> Vec<Prim> {
    let drawn = f.frame(w, 16);
    let rows: Vec<(f32, f32)> = w.access(&drawn).iter().filter(|n| n.role == Role::ListItem && n.key.starts_with("Row")).map(Node::centre).collect();
    assert!(rows.len() >= 2, "the fake server has drives");
    f.click(w, rows[1]);
    f.quiet(w);
    let actions = f.node(w, |n| n.role == Role::Button && n.label == "Действия с диском").centre();
    f.click(w, actions);
    f.quiet(w);
    let format = f.node(w, |n| n.label.starts_with("Форматировать")).centre();
    f.click(w, format);
    f.quiet(w)
}

#[test]
fn remote_rest_press() {
    let (mut w, mut f, _) = remote((1140.0, 678.0));
    let actions = f.node(&mut w, |n| n.role == Role::Button && n.label == "Действия с диском").centre();
    f.assert_press_rests(&mut w, actions, "Диски: «Действия с диском»");
}

#[test]
fn remote_rest_presses() {
    let (mut w, mut f, rest) = remote((1140.0, 678.0));
    let tried = f.assert_presses_local(&mut w, &rest, "Диски, покой");
    assert!(tried > 0, "«Диски» at rest let the Mac press their glass buttons (Hint::Press): none seen");
    let sheet = format_sheet(&mut w, &mut f);
    f.assert_presses_local(&mut w, &sheet, "Диски, лист форматирования");
}

#[test]
fn remote_rest_segment() {
    let (mut w, mut f, _) = remote((1140.0, 678.0));
    format_sheet(&mut w, &mut f);
    let other = f.node(&mut w, |n| n.role == Role::Radio && !n.selected && n.key.starts_with("Choose(Fs")).centre();
    f.click(&mut w, other);
    let start = f.frame(&mut w, 16);
    let mid = f.frame(&mut w, 90);
    let rest = f.quiet(&mut w);
    nova_app::prints::assert_rest("Диски: другая файловая система, 16 мс", &start, &rest);
    nova_app::prints::assert_rest("Диски: другая файловая система, 106 мс", &mid, &rest);
}

#[test]
fn remote_rest_stretch() {
    let (mut w, mut f, _) = remote((1140.0, 420.0));
    f.assert_no_stretch(&mut w, (700.0, 300.0), -90.0, "Диски: список дисков у верха");
}
