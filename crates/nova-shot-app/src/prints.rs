// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of Разметка's `Prim`s (`nova_app::prints`) in the states it is
//! seen in, compared with `prints.txt` beside `Cargo.toml`: a move of
//! shared code (the scroller, T18) must leave every list as it was, bit
//! for bit. `NOVA_PRINTS_WRITE=1 cargo test -p nova-shot-app prints`
//! rewrites the etalon after a change meant to show.
//!
//! The window opens a screenshot of the test's own and is driven through
//! [`App`] on the frames of [`Frames`]; what its threads make comes back
//! through the waker, and a frame is taken once that is quiet. The
//! pointer never rests on a button, so no tooltip (timed by the wall
//! clock) shows.
//!
//! The message a zoom leaves («150 %», 2,4 s) is timed by the wall clock
//! too, not by the frames: under load it is gone by the time a scene is
//! taken, at rest it is not. [`steady`] takes it out of every scene before
//! it is printed; [`a_zoom_says_how_close`] sees it come.

use crate::ui::Act;
use crate::window::{tests::hit_rect, ShotWindow};
use nova_app::prints::Frames;
use nova_app::{App, Button, Cx, Event, Key, KeyEvent, Mode, Mods, Prim, Strip};
use nova_shot::ToolKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

/// The id of the message's glass ([`crate::ui::Ui::toast`]).
const TOAST: &str = "shot-toast-0";

/// `prims` without the message, if one is drawn: its glass, the glass's
/// shadows and the text that follows the glass.
fn steady(prims: Vec<Prim>) -> Vec<Prim> {
    let mut out = Vec::with_capacity(prims.len());
    let mut after_glass = false;
    for p in prims {
        let toast = match &p {
            Prim::Plate { id, .. } => id == TOAST,
            Prim::Shadow { id, .. } => Prim::shadow_group(id) == TOAST,
            Prim::Text { .. } => after_glass,
            _ => false,
        };
        after_glass = matches!(&p, Prim::Plate { id, .. } if id == TOAST);
        if !toast {
            out.push(p);
        }
    }
    out
}

/// Zoomed in with ⌃=, the window says how close: on the next frame the
/// message's glass and «150 %», where two steps from the fitted size lead.
#[test]
fn a_zoom_says_how_close() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = Frames::new((1000.0, 700.0), Some(Strip { height: crate::strip::STRIP as f32, controls: 84.0 }));
    let mut w = ShotWindow::open(screenshot(), f.waker());
    f.quiet(&mut w);
    zoom_in(&mut w);
    let prims = f.frame(&mut w, 16);
    let glass = prims.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == TOAST));
    let glass = glass.unwrap_or_else(|| panic!("no message after a zoom"));
    let said = match prims.get(glass + 1) {
        Some(Prim::Text { text, .. }) => text.as_str(),
        p => panic!("the message's glass is followed by {p:?}"),
    };
    assert_eq!(said, "150 %", "the message after a zoom");
    assert!(prims.len() - steady(prims.clone()).len() >= 3, "the message's glass, its shadows and its text taken out");
}

/// The picture is drawn from pixels made for the view it is in, one to
/// one at the frames' scale 1 ([`crate::layers::Layers::picture`]), not
/// the last ones stretched while the thread makes those.
fn sharp(prims: &[Prim]) -> bool {
    prims.iter().any(|p| matches!(p, Prim::Bitmap { rect, src: Some(src), .. } if (src.w - rect.w).abs() < 0.5 && (src.h - rect.h).abs() < 0.5))
}

/// ⌃= twice.
fn zoom_in(w: &mut ShotWindow) {
    let ctrl = Mods { ctrl: true, ..Mods::default() };
    for _ in 0..2 {
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: Key::Char('='), mods: ctrl, text: Some("=".into()), repeat: false }));
    }
}

/// The screenshot's name is drawn: one file, one window at a time.
static ONE: Mutex<()> = Mutex::new(());

/// An 800×450 screenshot, its pixels a gradient crossed by a pattern.
fn screenshot() -> PathBuf {
    let dir = std::env::temp_dir().join("nova-shot-prints");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = (800u32, 450u32);
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, (i % 7 * 36) as u8, 255]).collect();
    let path = dir.join("Снимок экрана.png");
    std::fs::write(&path, nova_shot::image::encode_png(w, h, &rgba).unwrap()).unwrap();
    path
}

/// The centre of where `act` was last drawn to be pressed.
fn at(w: &ShotWindow, act: Act) -> (f32, f32) {
    let r = hit_rect(w, act).unwrap_or_else(|| panic!("{act:?} is not drawn"));
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = Frames::new((1000.0, 700.0), Some(Strip { height: crate::strip::STRIP as f32, controls: 84.0 }));
    let mut w = ShotWindow::open(screenshot(), f.waker());
    let mut out = Vec::new();

    out.push(("покой", f.quiet(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.quiet(&mut w)));
    f.mode = Mode::Light;
    f.quiet(&mut w);

    // Another tool of the toolbar.
    let tool = at(&w, Act::Tool(ToolKind::Box));
    f.click(&mut w, tool);
    out.push(("выбран инструмент", f.quiet(&mut w)));

    // A box dragged over the picture.
    f.hold(&mut w, (380.0, 300.0));
    w.event(&mut Cx::default(), Event::Motion { pos: (520.0, 380.0), mods: Mods::default() });
    w.event(&mut Cx::default(), Event::Release { pos: (620.0, 450.0), button: Button::Left, mods: Mods::default() });
    out.push(("рамка", f.quiet(&mut w)));

    // «Готово» held down: the glass grows where the finger is, nothing is saved yet.
    let done = at(&w, Act::Done);
    f.hold(&mut w, done);
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    f.let_go(&mut w, (500.0, 400.0));
    f.quiet(&mut w);

    // Zoomed in, the wheel moves the picture. Its pixels for the new view
    // are made on a thread: in a debug build on a busy runner that takes
    // longer than `quiet`'s silence, so the scene waits for them.
    zoom_in(&mut w);
    out.push(("приближено", f.quiet_until(&mut w, sharp)));
    f.wheel(&mut w, (500.0, 400.0), 0.0, 60.0);
    f.wheel(&mut w, (500.0, 400.0), 40.0, 60.0);
    out.push(("после прокрутки", f.quiet_until(&mut w, sharp)));
    out.into_iter().map(|(name, prims)| (name, steady(prims))).collect()
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), «Разметка» holds no button pressed
// and no picture pulled past its edge (the Mac moves them); each glass the
// Mac may press is pressed here too, at the same place.

/// The screenshot drawn remotely, at rest.
fn remote() -> (ShotWindow, Frames, Vec<Prim>) {
    let mut f = Frames::new((1000.0, 700.0), Some(Strip { height: crate::strip::STRIP as f32, controls: 84.0 }));
    f.remote = true;
    let mut w = ShotWindow::open(screenshot(), f.waker());
    let rest = f.quiet(&mut w);
    (w, f, rest)
}

#[test]
fn remote_rest_press() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    let done = at(&w, Act::Done);
    f.assert_press_rests(&mut w, done, "Разметка: «Готово»");
}

#[test]
fn remote_rest_presses() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, rest) = remote();
    let tried = f.assert_presses_local(&mut w, &rest, "Разметка, покой");
    assert!(tried > 0, "«Разметка» lets the Mac press its glass buttons (Hint::Press): none seen");
}

/// Zoomed in and moved to its top-left corner, then pulled past it.
#[test]
fn remote_rest_stretch() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    zoom_in(&mut w);
    f.quiet_until(&mut w, sharp);
    for _ in 0..4 {
        f.wheel(&mut w, (500.0, 400.0), -4000.0, -4000.0);
    }
    f.quiet_until(&mut w, sharp);
    f.assert_no_stretch(&mut w, (500.0, 400.0), -90.0, "Разметка: приближенный снимок у верха");
}
