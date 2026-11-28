// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of «Программы»' `Prim`s (`nova_app::prints`) in the states it
//! is seen in, compared with `prints.txt` beside `Cargo.toml`: the move of
//! the wave's cell into `nova_shell_ui::launcher::cell` (T21) and of the
//! scroller (T18) must leave every list as it was, bit for bit.
//! `NOVA_PRINTS_WRITE=1 cargo test -p nova-programs-app prints` rewrites
//! the etalon after a change meant to show.
//!
//! The window is the one the app makes, talking to a fake compositor on a
//! socket of the test's own (`NOVA_COMP_SOCKET`), which lists programs
//! with a letter, NovaOS's own face and an icon of their own. It is
//! driven through [`App`] on the frames of [`Frames`]; the wave starts at
//! the first frame of that clock, so its middle is the same on every run.
//! A notch of the wheel with less motion ([`Frames::motion`]) jumps: the
//! frame after it is printed too.

use crate::window::ProgramsWindow;
use nova_app::prints::{alone, Frames};
use nova_app::{App, Button, Cx, Event, Key, KeyEvent, Mode, Mods, Prim, Strip};
use nova_ipc::{AppInfo, Message};
use nova_shell_ui::AppsWave;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check_alone("prints::prints_match_the_etalon", env!("CARGO_MANIFEST_DIR"), scenes);
}

/// Each scene prints the same run to run and shows what the others do
/// not; the icon file, an own face and the letters are all drawn.
#[test]
fn prints_are_steady_and_distinct() {
    alone("prints::prints_are_steady_and_distinct", steady_and_distinct);
}

fn steady_and_distinct() {
    let a = scenes();
    nova_app::prints::assert_steady(&a, &scenes());
    let rest = &a.iter().find(|(n, _)| *n == "покой").unwrap().1;
    assert!(rest.iter().any(|p| matches!(p, Prim::Bitmap { .. })), "the icon file is drawn");
    assert!(rest.iter().any(|p| matches!(p, Prim::Icon { .. })), "an own face is drawn");
}

/// The socket is named by the process's environment: one window at a
/// time, in one process ([`alone`] runs its children one at a time too).
static ONE: Mutex<()> = Mutex::new(());

/// A folder of the test's own with an icon file in it.
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-programs-prints-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">"##,
        r##"<rect x="1" y="1" width="14" height="14" rx="3" fill="#3a8fd8"/><circle cx="8" cy="8" r="4" fill="#ffffff"/></svg>"##
    );
    std::fs::write(dir.join("icon.svg"), svg).unwrap();
    dir
}

/// Sixty programs, more than the window holds: letters, NovaOS's own
/// faces, one hidden, one with an icon file.
fn programs(dir: &Path) -> Vec<AppInfo> {
    let mut apps: Vec<AppInfo> = (0..60)
        .map(|i| AppInfo { name: format!("Программа {i:02}"), file: format!("p{i:02}.desktop"), hidden: false, package: None, icon: None, app_id: "".into() })
        .collect();
    apps[0].name = "Gimp".into();
    apps[0].icon = Some(dir.join("icon.svg").to_string_lossy().into_owned());
    apps[1] = AppInfo { name: "Диски".into(), file: "nova-disks.desktop".into(), app_id: "nova-disks".into(), ..apps[1].clone() };
    apps[2] = AppInfo { name: "Разметка".into(), file: "nova-shot.desktop".into(), app_id: "nova-shot".into(), ..apps[2].clone() };
    apps[3].hidden = true;
    apps
}

/// A compositor that lists `apps` to the first window that connects and
/// reads whatever it says after.
fn fake_compositor(socket: &Path, apps: Vec<AppInfo>) {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let list = Message::AppList { apps, removing: None, show_hidden: true };
        let _ = stream.write_all(&nova_ipc::to_line(&list));
        for line in BufReader::new(stream).lines() {
            if line.is_err() {
                break;
            }
        }
    });
}

/// Where the name `name` is drawn: inside its program's cell.
fn label(prims: &[Prim], name: &str) -> (f32, f32) {
    prims
        .iter()
        .find_map(|p| match p {
            Prim::Text { pos, text, .. } if text == name => Some((pos.0 + 4.0, pos.1 + 4.0)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("«{name}» is not drawn"))
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = folder();
    let socket = dir.join("comp.sock");
    fake_compositor(&socket, programs(&dir));
    std::env::set_var("NOVA_COMP_SOCKET", &socket);
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut w = ProgramsWindow::new(Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    }));
    // The list and the icon, taken in before the first frame: the wave
    // starts with the frame that has them.
    let mut wait = Duration::from_secs(5);
    while woke.recv_timeout(wait).is_ok() {
        w.wake(&mut Cx::default());
        wait = Duration::from_millis(300);
    }
    let mut f = Frames::new((1232.0, 600.0), Some(Strip { height: crate::TITLE_STRIP as f32, controls: 84.0 }));
    let mut out = Vec::new();

    f.frame(&mut w, 16);
    out.push(("середина волны", f.frame(&mut w, (AppsWave::SECS * 500.0) as u64)));
    let rest = f.settled(&mut w);
    let gimp = label(&rest, "Gimp");
    out.push(("покой", rest));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.settled(&mut w)));
    f.mode = Mode::Light;

    // The right button on a program: its menu.
    w.event(&mut Cx::default(), Event::Press { pos: gimp, button: Button::Right, clicks: 1, mods: Mods::default() });
    out.push(("меню программы", f.settled(&mut w)));
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key: Key::Escape, mods: Mods::default(), text: None, repeat: false }));
    f.settled(&mut w);

    // The wheel over the grid.
    f.wheel(&mut w, (600.0, 300.0), 0.0, 60.0);
    f.wheel(&mut w, (600.0, 300.0), 0.0, 60.0);
    out.push(("после прокрутки", f.settled(&mut w)));

    // With less motion a notch jumps: the next frame is where it ends.
    f.motion = false;
    f.wheel(&mut w, (600.0, 300.0), 0.0, 60.0);
    out.push(("меньше движения: прокрутка", f.frame(&mut w, 16)));
    drop(w);
    std::env::remove_var("NOVA_COMP_SOCKET");
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), «Программы» hold no frame of the
// wave and no grid pulled past its edge (the Mac moves them); each glass
// the Mac may press is pressed here too, at the same place. Each in a
// process of its own ([`alone`]).

/// The window over the fake compositor's programs, drawn remotely from
/// its first frame on; `body` with it. The socket's variable is unset after.
fn remotely_shown(body: impl FnOnce(&mut ProgramsWindow, &mut Frames)) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = folder();
    let socket = dir.join("comp.sock");
    fake_compositor(&socket, programs(&dir));
    std::env::set_var("NOVA_COMP_SOCKET", &socket);
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut w = ProgramsWindow::new(Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    }));
    let mut wait = Duration::from_secs(5);
    while woke.recv_timeout(wait).is_ok() {
        w.wake(&mut Cx::default());
        wait = Duration::from_millis(300);
    }
    let mut f = Frames::new((1232.0, 600.0), Some(Strip { height: crate::TITLE_STRIP as f32, controls: 84.0 }));
    f.remote = true;
    body(&mut w, &mut f);
    drop(w);
    std::env::remove_var("NOVA_COMP_SOCKET");
}

/// The wave's first frame and its middle: the grid at rest.
#[test]
fn remote_rest_wave() {
    alone("prints::remote_rest_wave", || {
        remotely_shown(|w, f| {
            let start = f.frame(w, 16);
            let mid = f.frame(w, (AppsWave::SECS * 500.0) as u64);
            let rest = f.settled(w);
            nova_app::prints::assert_rest("Программы: волна, первый кадр", &start, &rest);
            nova_app::prints::assert_rest("Программы: середина волны", &mid, &rest);
        })
    });
}

#[test]
fn remote_rest_presses() {
    alone("prints::remote_rest_presses", || {
        remotely_shown(|w, f| {
            let rest = f.settled(w);
            f.assert_presses_local(w, &rest, "Программы, покой");
        })
    });
}

#[test]
fn remote_rest_stretch() {
    alone("prints::remote_rest_stretch", || {
        remotely_shown(|w, f| {
            f.settled(w);
            f.assert_no_stretch(w, (600.0, 300.0), -90.0, "Программы: сетка у верха");
        })
    });
}
