// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An agent asks the user instead of being refused, for what is the user's
//! call but harmless once they agree: «Не беспокоить» on, a shortcut,
//! Wi‑Fi off (`crate::ipc::agent::ask`). The compositor starts
//! `nova-polkit-agent --ask` for the request: the password window without
//! a password, which the agent's hands keep off as off the password window
//! (`NovaState::agent_ask_has_input` in `session/polkit_agent.rs`: the
//! compositor knows its pid). The
//! request waits, unanswered, until the user clicks: «Разрешить» runs it as
//! if it had never been asked, «Отмена» (Esc, closing the window) refuses
//! it. One ask at a time; another agent's waits are refused meanwhile.
//!
//! The user's own desktop is asked for the same way (`Request::UserDesk`,
//! nova-mcp's `desk_use("user")`), whichever door the agent's tools come
//! through: where an agent works is not its own call. Only a desktop a
//! person sits at asks ([`Asking::person`]); a headless or nested NovaOS
//! is somebody's test world and has no one to click.
//!
//! No timeout: the user decides when they are back, and the agent's tool
//! call waits like a person's question would. The agent going away (its
//! socket closed) takes its window down.

use crate::keyboard::keymap::{self, Table};
use nova_ipc::{Request, SystemChange};
use std::process::{Command, Stdio};

/// The program that shows the window, next to the compositor.
pub(crate) const PROGRAM: &str = "nova-polkit-agent";

/// The ask on screen now.
#[derive(Debug, Default)]
pub(crate) struct Asking {
    /// The window's process, while it is shown.
    pid: Option<u32>,
    /// The control socket client whose request waits for it.
    client: Option<u64>,
    /// Whether a person sits at this desktop ([`Self::at`]).
    person: bool,
}

/// Set to 1 for a headless NovaOS whose check plays the person at it
/// (`scripts/check-user-desk` answers the window itself).
const PLAYED: &str = "NOVA_ASK_PERSON";

/// How much of an agent's reason the window shows: a sentence or two, not a page.
const WHY_MAX: usize = 160;

/// `why` as the window shows it: one line, cut at [`WHY_MAX`] letters.
fn reason(why: &str) -> String {
    let line = why.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(WHY_MAX) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

/// What a request asks of the user, in the window's words: what the agent
/// wants («включить «Не беспокоить»») and what follows from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Words {
    pub what: String,
    pub detail: String,
}

/// The words for `req`, when it is one that is asked. `shortcut` tells of
/// an action (by name, in the macOS table or not) what Settings → Сочетания
/// calls it and its chords now.
pub(crate) fn words(req: &Request, shortcut: impl Fn(&str, bool) -> Option<(String, Vec<String>)>) -> Option<Words> {
    let w = |what: &str, detail: String| Some(Words { what: what.into(), detail });
    let chords = |list: &[String]| if list.is_empty() { "без сочетания".to_owned() } else { list.join(" или ") };
    // «Новый терминал»: было Alt+Enter — or the bare name of an action not known.
    let was = |action: &str, mac: bool| match shortcut(action, mac) {
        Some((label, now)) => format!("«{label}»: было {}", chords(&now)),
        None => action.to_owned(),
    };
    match req {
        Request::SetFocus { on: true, .. } => w("включить «Не беспокоить»", "Уведомления не будут показываться.".into()),
        Request::SetShortcut { action, chords: to, mac } => w("сменить сочетание клавиш", format!("{}, станет {}.", was(action, *mac), chords(to))),
        Request::ResetShortcut { action: Some(action), mac } => w("вернуть сочетание клавиш", format!("{}, станет как по умолчанию.", was(action, *mac))),
        Request::ResetShortcut { action: None, .. } => w("вернуть все сочетания клавиш", "Ваши изменения в Сочетаниях пропадут.".into()),
        Request::SetSystem { change: SystemChange::Wifi(false) } => w("выключить Wi‑Fi", "Связь пропадёт, пока Wi‑Fi не включат.".into()),
        Request::UserDesk { why, .. } => w(
            "работать на вашем рабочем столе",
            // The reason first: the window shows a line of it, and it is what the user decides on.
            format!("Зачем: {}", reason(why)),
        ),
        _ => None,
    }
}

/// The command line of the window for `words`, asked by process `pid`.
pub(crate) fn command(socket: &std::ffi::OsStr, words: &Words, pid: Option<u32>) -> Command {
    let mut c = Command::new(nova_launch::sibling(PROGRAM));
    c.arg("--ask").arg(&words.what).arg("--detail").arg(&words.detail);
    if let Some(pid) = pid {
        c.arg("--pid").arg(pid.to_string());
    }
    c.env("WAYLAND_DISPLAY", socket)
        .env_remove("XDG_ACTIVATION_TOKEN")
        .env_remove("DESKTOP_STARTUP_ID")
        .stdin(Stdio::null());
    c
}

impl Asking {
    /// For a desktop on `backend`: a person sits at a monitor or a remote
    /// client; a headless or nested NovaOS is a test world of whoever started it.
    pub(crate) fn at(backend: crate::BackendKind) -> Self {
        let played = std::env::var_os(PLAYED).is_some_and(|v| v == "1");
        Asking { person: played || !matches!(backend, crate::BackendKind::Headless | crate::BackendKind::Winit), ..Default::default() }
    }

    /// Whether a person sits at this desktop: someone to ask, and someone
    /// whose windows an agent must not take without asking.
    pub(crate) fn person(&self) -> bool {
        self.person
    }

    /// The window's process, while one is shown.
    pub(crate) fn shown(&self) -> Option<u32> {
        self.pid
    }

    /// Whether control socket client `client` waits for the user's answer.
    pub(crate) fn waits_for(&self, client: u64) -> bool {
        self.client == Some(client)
    }

    /// Window `pid` is shown for `client`.
    pub(crate) fn begin(&mut self, pid: u32, client: u64) {
        *self = Asking { pid: Some(pid), client: Some(client), person: self.person };
    }

    /// Window `pid` is answered (or gone): nothing is asked, unless another
    /// window came since.
    pub(crate) fn end(&mut self, pid: u32) {
        if self.pid == Some(pid) {
            *self = Asking { person: self.person, ..Default::default() };
        }
    }
}

/// Whether `req` would be carried out once allowed, tried on a copy of
/// the shortcuts as the request itself is (`ipc::handle`): a chord the
/// keymap refuses is said at once, without asking the user for nothing.
pub(crate) fn check(shortcuts: &keymap::Config, desks: usize, req: &Request) -> Result<(), String> {
    let table = |mac: bool| if mac { Table::Mac } else { Table::Pc };
    let mut copy = shortcuts.clone();
    match req {
        Request::SetShortcut { action, chords, mac } => keymap::set(&mut copy, table(*mac), action, chords, desks),
        Request::ResetShortcut { action, mac } => keymap::reset(&mut copy, table(*mac), action.as_deref()),
        Request::UserDesk { why, .. } if why.trim().is_empty() => {
            Err("say why the user's own desktop is needed (the user reads it before answering); checks and tests go on your testing desktop".into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(name: &str, mac: bool) -> Option<(String, Vec<String>)> {
        let now = if mac { vec![] } else { vec!["Alt+Enter".to_string()] };
        (name == "terminal").then(|| ("Новый терминал".to_string(), now))
    }

    #[test]
    fn what_is_asked_is_said_in_the_users_words() {
        let dnd = words(&Request::SetFocus { on: true, mode: None }, label).unwrap();
        assert_eq!(dnd.what, "включить «Не беспокоить»");
        let key = Request::SetShortcut { action: "terminal".into(), chords: vec!["Super+Enter".into()], mac: false };
        assert_eq!(words(&key, label).unwrap().detail, "«Новый терминал»: было Alt+Enter, станет Super+Enter.");
        let mac = Request::SetShortcut { action: "terminal".into(), chords: vec![], mac: true };
        assert_eq!(words(&mac, label).unwrap().detail, "«Новый терминал»: было без сочетания, станет без сочетания.");
        let reset = Request::ResetShortcut { action: Some("frob".into()), mac: false };
        assert_eq!(words(&reset, label).unwrap().detail, "frob, станет как по умолчанию.", "an unknown action by its name");
        assert_eq!(words(&Request::SetSystem { change: SystemChange::Wifi(false) }, label).unwrap().what, "выключить Wi‑Fi");
    }

    #[test]
    fn what_needs_no_asking_is_not_asked() {
        assert_eq!(words(&Request::SetFocus { on: false, mode: None }, label), None, "turning it off hides nothing");
        assert_eq!(words(&Request::SetSystem { change: SystemChange::Wifi(true) }, label), None);
        assert_eq!(words(&Request::Lock, label), None);
    }

    #[test]
    fn the_users_desktop_is_asked_for_with_the_agents_reason() {
        let lend = |why: &str| Request::UserDesk { why: why.into(), lent: false };
        let w = words(&lend("проверить  имена\nподписок"), label).unwrap();
        assert_eq!(w.what, "работать на вашем рабочем столе");
        assert_eq!(w.detail, "Зачем: проверить имена подписок", "{}", w.detail);
        let long = words(&lend(&"ё".repeat(1000)), label).unwrap().detail;
        assert!(long.ends_with('…') && long.chars().count() < 200, "a page of reasons is cut: {}", long.chars().count());
        let config = keymap::Config::default();
        assert!(check(&config, 3, &lend("  ")).is_err_and(|e| e.contains("say why")), "no reason, no question");
        assert_eq!(check(&config, 3, &lend("закрыть окно")), Ok(()));
    }

    #[test]
    fn only_a_desktop_with_a_person_at_it_asks() {
        use crate::BackendKind as B;
        assert!(Asking::at(B::Udev).person() && Asking::at(B::Remote).person());
        assert!(!Asking::at(B::Headless).person() && !Asking::at(B::Winit).person(), "a test world has no one to click");
        let mut a = Asking::at(B::Udev);
        a.begin(10, 1);
        a.end(10);
        assert!(a.person(), "an answered window does not change who sits here");
    }

    #[test]
    fn a_later_window_is_not_ended_by_an_earlier_answer() {
        let mut a = Asking::default();
        a.begin(10, 1);
        assert_eq!((a.shown(), a.waits_for(1), a.waits_for(2)), (Some(10), true, false));
        a.end(9);
        assert_eq!(a.shown(), Some(10), "another window's answer");
        a.end(10);
        assert_eq!((a.shown(), a.waits_for(1)), (None, false));
    }

    #[test]
    fn a_shortcut_the_keymap_refuses_is_not_asked() {
        let config = keymap::Config::default();
        let set = |action: &str, chord: &str| Request::SetShortcut { action: action.into(), chords: vec![chord.into()], mac: false };
        assert_eq!(check(&config, 3, &set("terminal", "Super+Enter")), Ok(()));
        assert!(check(&config, 3, &set("quit", "Alt+Q")).is_err(), "a fixed one");
        assert!(check(&config, 3, &set("frob", "Alt+Q")).is_err());
        assert_eq!(check(&config, 3, &Request::SetFocus { on: true, mode: None }), Ok(()));
    }

    #[test]
    fn the_window_is_told_what_and_by_whom() {
        let w = Words { what: "выключить Wi‑Fi".into(), detail: "Связь пропадёт.".into() };
        let c = command(std::ffi::OsStr::new("wayland-nova"), &w, Some(42));
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["--ask", "выключить Wi‑Fi", "--detail", "Связь пропадёт.", "--pid", "42"]);
        assert!(c.get_envs().any(|(k, v)| k == "WAYLAND_DISPLAY" && v == Some(std::ffi::OsStr::new("wayland-nova"))));
    }
}
