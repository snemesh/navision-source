// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prints of the password window's `Prim`s (`nova_app::prints`) in the
//! states it is seen in, compared with `prints.txt` beside `Cargo.toml`:
//! a move of shared code (T18–T21) must leave every list as it was, bit
//! for bit. `NOVA_PRINTS_WRITE=1 cargo test -p nova-polkit-agent prints`
//! rewrites the etalon after a change meant to show.
//!
//! The window is driven as a person would: keys, presses and the wheel
//! through [`App`], on the frames of [`Frames`] (a clock of the test's
//! own, an hour past the wall clock: a press timed by the wall clock is
//! at rest by then).

use crate::window::{
    app::AuthWindow,
    mailbox::{Mailbox, WindowPrompt},
    ui,
};
use nova_app::prints::Frames;
use nova_app::{App, Cx, Event, Key, KeyEvent, Mode, Mods, Prim};
use nova_paint::access::Role;
use nova_polkit::{
    actions::Text,
    driver,
    prompt::{Answers, Prompt, View, Words},
};
use std::path::Path;
use std::sync::Arc;

#[test]
fn prints_match_the_etalon() {
    nova_app::prints::check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("prints.txt"), &scenes());
}

/// Each scene prints the same run to run, and shows what the others do not.
#[test]
fn prints_are_steady_and_distinct() {
    nova_app::prints::assert_steady(&scenes(), &scenes());
}

fn admin(command: Option<nova_polkit::root::Command>) -> View {
    let root = command.is_some();
    let text = Text { subtitle: "«Диски» хотят отформатировать /dev/nvme1n1".into(), detail: (!root).then(|| "Samsung SSD 990 PRO".into()), command };
    let action_id = if root { nova_polkit::root::ACTION } else { "org.freedesktop.udisks2.modify-device" };
    View { id: 7, text, user: "demo".into(), action_id: action_id.into(), words: Words::admin("demo") }
}

/// The dialog of `view` at its own size, its mailbox and the agent's end.
fn shown(view: View) -> (AuthWindow, Frames, Arc<Mailbox>, std::sync::mpsc::Receiver<driver::Input>) {
    let (tx, rx) = driver::channel();
    let (width, height) = ui::size(&view);
    let mailbox = Arc::new(Mailbox::default());
    let id = view.id;
    let mut w = AuthWindow::new(view, Answers::new(id, tx), mailbox.clone(), Arc::new(|| {}));
    w.wake(&mut Cx::default());
    (w, Frames::new((width as f32, height as f32), None), mailbox, rx)
}

fn key(w: &mut AuthWindow, key: Key, text: Option<&str>) {
    w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods: Mods::default(), text: text.map(str::to_owned), repeat: false }));
}

fn scenes() -> Vec<(&'static str, Vec<Prim>)> {
    let mut out = Vec::new();
    let (mut w, mut f, mailbox, _rx) = shown(admin(None));
    out.push(("покой", f.settled(&mut w)));
    f.mode = Mode::Dark;
    out.push(("покой, тёмная", f.settled(&mut w)));
    f.mode = Mode::Light;

    for c in "секрет1".chars() {
        key(&mut w, Key::Char(c), Some(&c.to_string()));
    }
    out.push(("введён пароль", f.settled(&mut w)));

    // «Разрешить» held down: the glass grows where the finger is.
    let allow = f.node(&mut w, |n| n.role == Role::Button && n.label == "Разрешить").centre();
    f.hold(&mut w, (allow.0 - 10.0, allow.1 + 3.0));
    out.push(("нажата кнопка", f.frame(&mut w, 16)));
    f.let_go(&mut w, (allow.0 + 400.0, allow.1 + 400.0));
    f.settled(&mut w);

    // Enter: the system checks; it says no.
    key(&mut w, Key::Enter, None);
    out.push(("проверка", f.settled(&mut w)));
    WindowPrompt(mailbox).retry(7, "Неверный пароль");
    w.wake(&mut Cx::default());
    out.push(("неверный пароль", f.settled(&mut w)));

    // A root command longer than its box, scrolled by the wheel.
    let line = (0..40).map(|i| format!("echo строка {i}")).collect::<Vec<_>>().join("\n");
    let command = nova_polkit::root::Command { line, cwd: Some("/home/user".into()), ..Default::default() };
    let (mut w, mut f, _mailbox, _rx) = shown(admin(Some(command)));
    out.push(("команда", f.settled(&mut w)));
    f.wheel(&mut w, (100.0, 150.0), 0.0, 40.0);
    f.wheel(&mut w, (100.0, 150.0), 0.0, 40.0);
    out.push(("после прокрутки", f.settled(&mut w)));
    out
}


// T57, the rule of rest: drawn for a viewer that took every kind of hint
// (`nova_app::prints::Frames::remote`), the dialog holds no button pressed
// and no command box pulled past its edge (the Mac moves them); each glass
// the Mac may press is pressed here too, at the same place.

#[test]
fn remote_rest_press() {
    let (mut w, mut f, _mailbox, _rx) = shown(admin(None));
    f.remote = true;
    f.settled(&mut w);
    let allow = f.node(&mut w, |n| n.role == Role::Button && n.label == "Разрешить").centre();
    f.assert_press_rests(&mut w, (allow.0 - 10.0, allow.1 + 3.0), "polkit: «Разрешить»");
}

#[test]
fn remote_rest_presses() {
    let (mut w, mut f, _mailbox, _rx) = shown(admin(None));
    f.remote = true;
    let rest = f.settled(&mut w);
    let tried = f.assert_presses_local(&mut w, &rest, "polkit, покой");
    assert!(tried > 0, "the dialog lets the Mac press its glass buttons (Hint::Press): none seen");
}

#[test]
fn remote_rest_stretch() {
    let line = (0..40).map(|i| format!("echo строка {i}")).collect::<Vec<_>>().join("\n");
    let command = nova_polkit::root::Command { line, cwd: Some("/home/user".into()), ..Default::default() };
    let (mut w, mut f, _mailbox, _rx) = shown(admin(Some(command)));
    f.remote = true;
    f.settled(&mut w);
    f.assert_no_stretch(&mut w, (100.0, 150.0), -60.0, "polkit: команда у верха");
}
