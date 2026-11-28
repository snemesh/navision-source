// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of the picture viewer's `Prim`s (`nova_app::prints`) in the
//! states it is seen in, compared with `prints.txt` beside `Cargo.toml`:
//! a move of shared code (the scroller, T18) must leave every list as it
//! was, bit for bit. `NOVA_PRINTS_WRITE=1 cargo test -p nova-view-app
//! prints` rewrites the etalon after a change meant to show.
//!
//! The window opens pictures of a folder of the test's own and is driven
//! through [`App`] on the frames of [`Frames`]; what its workers make
//! comes back through the waker, and a frame is taken once that is quiet.

use crate::window::ViewWindow;
use nova_app::prints::Frames;
use nova_app::{App, Cx, Event, Key, KeyEvent, Mode, Mods, Prim, Strip};
use nova_paint::Icon;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run and shows what the others do
/// not; the picture is drawn.
#[test]
fn prints_are_steady_and_distinct() {
    let a = scenes();
    nova_app::prints::assert_steady(&a, &scenes());
    assert!(a[0].1.iter().any(|p| matches!(p, Prim::Bitmap { .. })), "the picture is drawn");
}

/// The folder's name is drawn: one folder, one window at a time.
static ONE: Mutex<()> = Mutex::new(());

/// A picture of `w`×`h` whose every pixel differs from its neighbours.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, ((x ^ y) & 0xff) as u8, 255]);
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    drop(writer);
    out
}

/// «Отпуск»: a wide photo, a small one, a square one and a broken one.
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join("nova-view-prints").join("Отпуск");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a-море.png"), png(1200, 600)).unwrap();
    std::fs::write(dir.join("b-лодка.png"), png(40, 20)).unwrap();
    std::fs::write(dir.join("c-дом.png"), png(300, 300)).unwrap();
    std::fs::write(dir.join("d-битая.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();
    dir
}

fn shown(path: PathBuf) -> (ViewWindow, Frames) {
    let f = Frames::new((1000.0, 700.0), Some(Strip { height: crate::ui::STRIP as f32, controls: 84.0 }));
    (ViewWindow::open(Some(path), f.waker()), f)
}

fn key(w: &mut ViewWindow, key: Key, text: Option<&str>) {
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods: Mods::default(), text: text.map(str::to_owned), repeat: false }));
}

/// The picture is drawn: its decoding (a worker's) has landed.
fn drawn(prims: &[Prim]) -> bool {
    prims.iter().any(|p| matches!(p, Prim::Bitmap { .. }))
}

/// The centre of the toolbar's icon `icon`.
fn icon_at(prims: &[Prim], icon: Icon) -> (f32, f32) {
    prims
        .iter()
        .find_map(|p| match p {
            Prim::Icon { rect, icon: i, .. } if *i == icon => Some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {icon:?} drawn"))
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = folder();
    let mut out = Vec::new();

    let (mut w, mut f) = shown(dir.join("a-море.png"));
    let rest = f.quiet_until(&mut w, drawn);
    let plus = icon_at(&rest, Icon::Plus);
    out.push(("покой", rest));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.quiet(&mut w)));
    f.mode = Mode::Light;
    f.quiet(&mut w);

    key(&mut w, Key::Char('+'), Some("+"));
    out.push(("приближено", f.quiet(&mut w)));
    f.wheel(&mut w, (500.0, 400.0), 0.0, 60.0);
    f.wheel(&mut w, (500.0, 400.0), 40.0, 60.0);
    out.push(("после прокрутки", f.quiet(&mut w)));

    // «+» held down: the glass grows where the finger is, nothing happens yet.
    f.hold(&mut w, plus);
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    f.let_go(&mut w, (plus.0, plus.1 + 300.0));
    f.quiet(&mut w);

    key(&mut w, Key::Right, None);
    out.push(("следующая", f.quiet_until(&mut w, drawn)));

    let (mut w, mut f) = shown(dir.join("d-битая.png"));
    out.push(("не открылась", f.quiet(&mut w)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), «Просмотр» holds no button pressed
// and no picture pulled past its edge (the Mac moves them); each glass the
// Mac may press is pressed here too, at the same place.

/// «а-море» drawn remotely, at rest.
fn remote() -> (ViewWindow, Frames, Vec<Prim>) {
    let dir = folder();
    let (mut w, mut f) = shown(dir.join("a-море.png"));
    f.remote = true;
    let rest = f.quiet_until(&mut w, drawn);
    (w, f, rest)
}

#[test]
fn remote_rest_press() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, rest) = remote();
    let plus = icon_at(&rest, Icon::Plus);
    f.assert_press_rests(&mut w, plus, "Просмотр: «+»");
}

#[test]
fn remote_rest_presses() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, rest) = remote();
    let tried = f.assert_presses_local(&mut w, &rest, "Просмотр, покой");
    assert!(tried > 0, "«Просмотр» lets the Mac press its glass buttons (Hint::Press): none seen");
}

/// Zoomed in and moved to its top-left corner, then pulled past it.
#[test]
fn remote_rest_stretch() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut f, _) = remote();
    key(&mut w, Key::Char('+'), Some("+"));
    f.quiet(&mut w);
    for _ in 0..4 {
        f.wheel(&mut w, (500.0, 400.0), -4000.0, -4000.0);
    }
    f.quiet(&mut w);
    f.assert_no_stretch(&mut w, (500.0, 400.0), -90.0, "Просмотр: приближенный снимок у верха");
}
