// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog as a `nova-app` window: keys go to the password
//! field (Enter allows, Esc cancels), the glass buttons press and act on
//! release, a click in the field puts the caret between the dots. A root
//! command's box scrolls with the wheel anywhere in the window and with
//! PgUp/PgDn, keys the field has no use for. The agent's word (wrong password, done) arrives through the mailbox.
//! Dictation never reaches the field: the window reports no text field to
//! the input method. Screen readers and agents see it through [`access`].

mod access;

use super::{
    command::CommandBox,
    field::{Effect, SecretField},
    mailbox::{Mailbox, Ui},
    ui::{self, Act, Dots, State},
};
use nova_anim::RectF;
use nova_app::{input::typed, press::Buttons, App, Cx, Event, Key, Look, Measure, Prim, Waker};
use nova_polkit::prompt::{Answers, View};
use std::sync::Arc;
use zeroize_text::wipe;

/// One request's dialog.
pub struct AuthWindow {
    view: View,
    /// The command of a root request, and how far it is scrolled.
    command: Option<CommandBox>,
    answers: Answers,
    mailbox: Arc<Mailbox>,
    field: SecretField,
    /// «Неверный пароль» after a wrong try; «Введите пароль» for an empty one.
    error: Option<String>,
    /// What PAM said last.
    info: Option<String>,
    /// The password went to the system; its answer is awaited.
    checking: bool,
    /// The request is over (answered, cancelled or closed by the agent).
    done: bool,
    buttons: Buttons<Act>,
    hits: Vec<(RectF, Act)>,
    dots: Dots,
    /// The left button went down in the field and is still held.
    selecting: bool,
}

impl AuthWindow {
    pub fn new(view: View, answers: Answers, mailbox: Arc<Mailbox>, waker: Waker) -> Self {
        mailbox.set_waker(Some(waker.clone()));
        // Whatever came before the waker was set is read on the first wake.
        waker();
        Self {
            command: ui::command_box(&view),
            view,
            answers,
            mailbox,
            field: SecretField::default(),
            error: None,
            info: None,
            checking: false,
            done: false,
            buttons: Buttons::default(),
            hits: Vec::new(),
            dots: Dots::default(),
            selecting: false,
        }
    }

    fn hit_at(&self, pos: (f32, f32)) -> Option<(RectF, Act)> {
        let (x, y) = pos;
        self.hits.iter().rev().find(|(r, _)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).copied()
    }

    fn act(&mut self, cx: &mut Cx, act: Act) {
        match act {
            Act::Cancel => self.cancel(cx),
            Act::Allow => self.submit(cx),
            Act::Field => {}
        }
    }

    fn submit(&mut self, cx: &mut Cx) {
        if self.checking || self.done {
            return;
        }
        cx.redraw();
        if self.field.is_empty() && self.view.words.password() {
            self.error = Some("Введите пароль".into());
            return;
        }
        self.error = None;
        self.info = None;
        self.checking = true;
        self.answers.submit(self.field.take());
    }

    fn cancel(&mut self, cx: &mut Cx) {
        if !std::mem::replace(&mut self.done, true) {
            self.answers.cancel();
        }
        cx.close();
    }

    fn key(&mut self, cx: &mut Cx, k: &nova_app::KeyEvent) {
        // A secret-free transcript can be long too. Paging reads it; it never
        // answers the ask, and Enter remains ignored below.
        if matches!(k.key, Key::PageUp | Key::PageDown) {
            if self.command.as_mut().is_some_and(|c| c.page(k.key == Key::PageDown)) { cx.redraw(); }
            return;
        }
        // An ask is answered by a click: an Enter meant for the window under
        // it (the user was typing there when it opened) allows nothing.
        if !self.view.words.password() {
            if k.key == Key::Escape {
                self.cancel(cx);
            }
            return;
        }
        match k.key {
            Key::Escape => return self.cancel(cx),
            Key::Enter => return self.submit(cx),
            _ => {}
        }
        if self.checking {
            return;
        }
        let effect = match nova_app::edit_key(k).map(|(key, mods)| nova_edit::command(key, mods)) {
            Some(Some(command)) => self.field.apply(command),
            // A key that types: its text, unless a shortcut is held.
            Some(None) if !k.mods.cmd() => match typed(k.text.clone()) {
                Some(mut text) => {
                    let e = self.field.type_text(&text);
                    wipe(&mut text);
                    e
                }
                None => Effect::None,
            },
            _ => Effect::None,
        };
        self.after_edit(cx, effect);
    }

    fn after_edit(&mut self, cx: &mut Cx, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::Changed => {
                // Typing again: the red outline of the last try goes.
                self.error = None;
                cx.redraw();
            }
            Effect::Paste => cx.paste(),
        }
    }
}

impl App for AuthWindow {
    fn title(&self) -> String {
        self.view.words.window.clone()
    }

    /// A password window is never shown on a desktop other than the one
    /// that asked for it: the request is cancelled with the desktop (and
    /// the agent itself ends with the compositor that started it).
    fn reconnects(&self) -> bool {
        false
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let hits = std::mem::take(&mut self.hits);
        self.buttons.frame(look.now, look.motion, |a| hits.iter().any(|(_, h)| h == a));
        if let Some(c) = self.command.as_mut() {
            c.frame(look);
        }
        let st = State {
            view: &self.view,
            command: self.command.as_ref(),
            len: self.field.len(),
            caret: self.field.caret(),
            selection: self.field.selection(),
            error: self.error.as_deref(),
            info: self.info.as_deref(),
            checking: self.checking,
            buttons: &self.buttons,
        };
        let body = ui::body(&st, look, m);
        self.hits = body.hits;
        self.dots = body.dots;
        if let (Some(c), Some((view, (from, to)))) = (self.command.as_ref(), body.command) {
            let base = out.len() as u32;
            c.hint((base + from, base + to), view);
        }
        out.extend(body.prims);
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        match event {
            Event::Key(mut k) => {
                self.key(cx, &k);
                if let Some(text) = &mut k.text {
                    wipe(text);
                }
            }
            Event::Press { pos, button: nova_app::Button::Left, clicks, mods } => match self.hit_at(pos) {
                Some((r, a @ (Act::Cancel | Act::Allow))) => {
                    self.buttons.press(a, r, pos);
                    cx.redraw();
                }
                Some((_, Act::Field)) if !self.checking => {
                    let effect = if clicks >= 2 { self.field.apply(nova_edit::Command::SelectAll) } else { self.field.place(self.dots.at(pos.0), mods.shift) };
                    self.selecting = clicks < 2;
                    self.after_edit(cx, effect);
                }
                _ => {}
            },
            Event::Motion { pos, .. } => {
                if self.selecting {
                    let effect = self.field.place(self.dots.at(pos.0), true);
                    self.after_edit(cx, effect);
                }
                let under = self.hit_at(pos);
                if self.buttons.follow(under.as_ref().map(|(r, a)| (a, *r)), pos) {
                    cx.redraw();
                }
            }
            Event::Release { pos, button: nova_app::Button::Left, .. } => {
                self.selecting = false;
                let under = self.hit_at(pos).map(|(_, a)| a);
                if let Some(a) = self.buttons.release(under.as_ref()) {
                    self.act(cx, a);
                }
                cx.redraw();
            }
            Event::Scroll { dy, source, time, stop, .. } => {
                if self.command.as_mut().is_some_and(|c| c.wheel(dy, source, time, stop)) {
                    cx.redraw();
                }
            }
            Event::Paste(mut text) => {
                if !self.checking {
                    let effect = self.field.type_text(&text);
                    self.after_edit(cx, effect);
                }
                wipe(&mut text);
            }
            // Dictation and input methods never write a password.
            Event::Text(_) | Event::Preedit(_) => {}
            Event::Focus(_) | Event::Leave => cx.redraw(),
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        let (messages, next) = self.mailbox.take();
        for ui in messages {
            match ui {
                Ui::Retry(id, message) if id == self.view.id => {
                    self.error = Some(message);
                    self.checking = false;
                    self.field.clear();
                }
                Ui::Say(id, message) if id == self.view.id => self.info = Some(message),
                Ui::Close(id) if id == self.view.id => {
                    self.done = true;
                    cx.close();
                }
                _ => {}
            }
        }
        if next {
            // The agent stops, or this request ended and another waits.
            self.cancel(cx);
        }
        cx.redraw();
    }

    fn animating(&self) -> bool {
        self.buttons.moving() || self.command.as_ref().is_some_and(CommandBox::moving)
    }

    fn access(&self, drawn: &[Prim]) -> Vec<nova_app::access::Node> {
        self.access_nodes(drawn)
    }

    fn access_act(&mut self, cx: &mut Cx, node: &nova_app::access::Node, act: &nova_app::access::Act) -> bool {
        self.access_do(cx, node, act)
    }

    fn closing(&mut self, _cx: &mut Cx) {
        self.mailbox.set_waker(None);
        self.field.clear();
        if !std::mem::replace(&mut self.done, true) {
            self.answers.cancel();
        }
    }
}

/// Wiping text the toolkit handed over (a key's letters, a paste).
mod zeroize_text {
    /// Overwrites `text` in place and empties it.
    pub fn wipe(text: &mut String) {
        // SAFETY: zero bytes are valid UTF-8, and the string is emptied after.
        unsafe { text.as_bytes_mut().iter_mut().for_each(|b| std::ptr::write_volatile(b, 0)) };
        text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_app::{KeyEvent, Mods};
    use nova_polkit::{actions::Text, driver, prompt::Words};

    fn window() -> (AuthWindow, std::sync::mpsc::Receiver<driver::Input>, Arc<Mailbox>) {
        let (tx, rx) = driver::channel();
        let mailbox = Arc::new(Mailbox::default());
        let view = View { id: 3, text: Text { subtitle: "s".into(), ..Text::default() }, user: "u".into(), action_id: "a".into(), words: Words::admin("u") };
        let w = AuthWindow::new(view, Answers::new(3, tx), mailbox.clone(), Arc::new(|| {}));
        (w, rx, mailbox)
    }

    fn key(key: Key, text: Option<&str>) -> Event {
        Event::Key(KeyEvent { key, mods: Mods::default(), text: text.map(str::to_owned), repeat: false })
    }

    #[test]
    fn an_ask_is_answered_by_a_click_not_by_keys() {
        let (tx, rx) = driver::channel();
        let view = View { id: 5, text: Text { subtitle: "s".into(), ..Text::default() }, user: "u".into(), action_id: String::new(), words: Words::ask() };
        let mut w = AuthWindow::new(view, Answers::new(5, tx), Arc::new(Mailbox::default()), Arc::new(|| {}));
        let mut cx = Cx::default();
        w.event(&mut cx, key(Key::Char('y'), Some("y")));
        w.event(&mut cx, key(Key::Enter, None));
        assert!(rx.try_recv().is_err(), "an Enter meant elsewhere allows nothing");
        w.submit(&mut cx);
        assert!(matches!(rx.try_recv(), Ok(driver::Input::Answer { request: 5, .. })), "«Разрешить» allows with no password");
        let (tx, rx) = driver::channel();
        let view = View { id: 6, text: Text::default(), user: "u".into(), action_id: String::new(), words: Words::ask() };
        let mut w = AuthWindow::new(view, Answers::new(6, tx), Arc::new(Mailbox::default()), Arc::new(|| {}));
        w.event(&mut cx, key(Key::Escape, None));
        assert!(matches!(rx.try_recv(), Ok(driver::Input::Dismiss { request: 6 })), "Esc declines");
    }

    #[test]
    fn typing_then_enter_hands_over_the_password() {
        let (mut w, rx, _) = window();
        let mut cx = Cx::default();
        for c in ["p", "w"] {
            w.event(&mut cx, key(Key::Char(c.chars().next().unwrap()), Some(c)));
        }
        w.event(&mut cx, key(Key::Enter, None));
        match rx.try_recv() {
            Ok(driver::Input::Answer { request: 3, secret }) => assert_eq!(secret.as_str(), "pw"),
            other => panic!("{other:?}"),
        }
        assert!(w.checking && w.field.is_empty(), "the field holds no copy");
    }

    #[test]
    fn enter_on_an_empty_field_asks_for_the_password() {
        let (mut w, rx, _) = window();
        w.event(&mut Cx::default(), key(Key::Enter, None));
        assert!(rx.try_recv().is_err());
        assert_eq!(w.error.as_deref(), Some("Введите пароль"));
    }

    #[test]
    fn escape_cancels_and_closes() {
        let (mut w, rx, _) = window();
        let mut cx = Cx::default();
        w.event(&mut cx, key(Key::Escape, None));
        assert!(matches!(rx.try_recv(), Ok(driver::Input::Dismiss { request: 3 })));
        assert!(cx.requests().contains(&nova_app::Request::Close));
        w.closing(&mut cx);
        assert!(rx.try_recv().is_err(), "cancelled once");
    }

    #[test]
    fn a_wrong_password_clears_the_field_and_says_so() {
        let (mut w, _rx, mailbox) = window();
        let mut cx = Cx::default();
        w.event(&mut cx, key(Key::Char('x'), Some("x")));
        w.event(&mut cx, key(Key::Enter, None));
        let mut prompt = super::super::mailbox::WindowPrompt(mailbox);
        nova_polkit::prompt::Prompt::retry(&mut prompt, 3, "Неверный пароль");
        w.wake(&mut cx);
        assert_eq!((w.error.as_deref(), w.checking), (Some("Неверный пароль"), false));
        nova_polkit::prompt::Prompt::close(&mut prompt, 3);
        let mut cx = Cx::default();
        w.wake(&mut cx);
        assert!(cx.requests().contains(&nova_app::Request::Close));
    }

    #[test]
    fn dictation_never_types_and_copy_does_nothing() {
        let (mut w, _rx, _) = window();
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Text("секрет".into()));
        assert!(w.field.is_empty());
        w.event(&mut cx, key(Key::Char('a'), Some("a")));
        let copy = Event::Key(KeyEvent { key: Key::Char('c'), mods: Mods { ctrl: true, ..Mods::default() }, text: Some("c".into()), repeat: false });
        w.event(&mut cx, copy);
        assert!(!cx.requests().iter().any(|r| matches!(r, nova_app::Request::Copy(_))));
        assert_eq!(w.field.len(), 1, "⌘C typed nothing");
    }

    #[test]
    fn the_command_scrolls_by_wheel_and_page_keys_and_typing_still_types() {
        let (tx, _rx) = driver::channel();
        let line = (0..40).map(|i| format!("echo {i}")).collect::<Vec<_>>().join("\n");
        let command = nova_polkit::root::Command { line, ..Default::default() };
        let view = View { id: 4, text: Text { command: Some(command), ..Text::default() }, user: "u".into(), action_id: nova_polkit::root::ACTION.into(), words: Words::admin("u") };
        let mut w = AuthWindow::new(view, Answers::new(4, tx), Arc::new(Mailbox::default()), Arc::new(|| {}));
        let first = |w: &AuthWindow| w.command.as_ref().unwrap().hidden().0;
        let mut cx = Cx::default();
        w.event(&mut cx, key(Key::PageDown, None));
        assert_eq!(first(&w), 11);
        assert!(cx.redraws());
        let wheel = Event::Scroll { pos: (0.0, 0.0), dx: 0.0, dy: 1000.0, mods: Mods::default(), source: nova_app::ScrollSource::Continuous, time: 0, stop: false };
        let mut cx = Cx::default();
        w.event(&mut cx, wheel);
        assert!(cx.redraws() && w.animating(), "the lines move on in the next frame");
        w.command.as_mut().unwrap().advance(std::time::Instant::now(), true);
        assert_eq!(first(&w), 40 - super::super::command::ROWS);
        w.event(&mut Cx::default(), key(Key::PageUp, None));
        w.event(&mut Cx::default(), key(Key::Char('p'), Some("p")));
        assert_eq!((first(&w), w.field.len()), (17, 1), "letters go to the field");
    }

    #[test]
    fn wipe_zeroes_and_empties() {
        let mut s = String::from("secret");
        wipe(&mut s);
        assert!(s.is_empty());
        assert!(s.capacity() >= 6);
    }

    #[test]
    fn secret_free_transcript_pages_without_answering_on_enter() {
        let (tx, rx) = driver::channel();
        let line = (0..40).map(|i| format!("fixture field {i}")).collect::<Vec<_>>().join("\n");
        let view = View { id: 7, user: "fixture".into(), action_id: String::new(), words: Words::ask(),
            text: Text { command: Some(nova_polkit::root::Command { line, ..Default::default() }), ..Default::default() } };
        let (width, height) = ui::size(&view);
        let frames = nova_app::prints::Frames::new((width as f32, height as f32), None);
        let mut w = AuthWindow::new(view, Answers::new(7, tx), Arc::new(Mailbox::default()), frames.waker());
        w.event(&mut Cx::default(), key(Key::PageDown, None));
        assert_eq!(w.command.as_ref().unwrap().hidden().0, 11, "all transcript lines must be reachable");
        w.event(&mut Cx::default(), key(Key::Enter, None));
        assert!(rx.try_recv().is_err(), "paging must not enable keyboard approval");
        assert!(w.field.is_empty());
    }
}
