// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a click does to a program: end it, kill it, restart it, or ask
//! Помощник about it. A destructive click arms its button first and acts
//! on the second click: while the pointer rests on it, and for [`ARM_FOR`]
//! after it leaves (an agent's hands look before the second click, which
//! takes longer than a person's). Each act runs on a thread of its own
//! that lives as long as the act: ending waits until every process of the
//! program is gone (a pidfd each, no polling), however long that takes,
//! and the window offers «Убить» meanwhile. A relaunch goes back to the
//! window, which starts the program the way the dock does.

use nova_monitor::act::{self, Signal};
use nova_monitor::procs::{Group, Restart};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// How long an armed button waits for its second click once the pointer
/// left it. Why: long enough to read «Точно?» and come back, short enough
/// that a forgotten armed button does not end a program at a stray click
/// later. While the pointer rests on it, it waits without a limit: a click
/// there is meant for it.
pub const ARM_FOR: Duration = Duration::from_secs(4);
/// How long a finished act's line stays under the buttons.
pub const NOTE_FOR: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Restart,
    End,
    Kill,
}

/// How an act is going, by program.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Working(String),
    Done(String, Instant),
    Failed(String, Instant),
}

enum Outcome {
    Done(String, String),
    Failed(String, String),
    Relaunch(String, Vec<String>),
}

pub struct Acts {
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    wake: nova_app::Waker,
    pub status: HashMap<String, Status>,
    /// The button clicked once, waiting for its second click.
    armed: Option<Armed>,
}

/// A button clicked once: whose, which, and since when its wait runs —
/// none while the pointer rests on it.
struct Armed {
    key: String,
    verb: Verb,
    since: Option<Instant>,
}

impl Armed {
    fn on(&self, key: &str, verb: Verb, now: Instant) -> bool {
        self.key == key && self.verb == verb && self.since.is_none_or(|at| now.duration_since(at) < ARM_FOR)
    }
}

/// Why a verb cannot be done to `g`, if it cannot.
pub fn refusal(g: &Group, verb: Verb) -> Option<&'static str> {
    match (&g.restart, verb) {
        (Restart::Session, _) => Some("Это сам NovaOS: перезапусти его из меню питания"),
        (_, Verb::End | Verb::Kill) if !g.own => Some("Системный процесс: завершить его может только root"),
        (Restart::Root(_), Verb::Restart) => Some("Системная служба: перезапуск — через sudo systemctl restart"),
        (Restart::No, Verb::Restart) => Some("Эту программу не перезапускают отсюда — её можно только завершить"),
        _ => None,
    }
}

impl Acts {
    pub fn new(wake: nova_app::Waker) -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, wake, status: HashMap::new(), armed: None }
    }

    /// Whether `verb` on `key` is armed now.
    pub fn is_armed(&self, key: &str, verb: Verb, now: Instant) -> bool {
        self.armed.as_ref().is_some_and(|a| a.on(key, verb, now))
    }

    /// The pointer is over `over` now (a verb's button, or none): resting on
    /// the armed button holds it; leaving starts its [`ARM_FOR`].
    pub fn hover(&mut self, over: Option<(&str, Verb)>, now: Instant) {
        let Some(a) = self.armed.as_mut() else { return };
        let on = over.is_some_and(|(key, verb)| a.key == key && a.verb == verb);
        match (on, a.since) {
            (true, Some(at)) if now.duration_since(at) < ARM_FOR => a.since = None,
            (false, None) => a.since = Some(now),
            _ => {}
        }
    }

    /// A click on `verb` for `g`: the first arms it, the second does it.
    /// Returns whether it acted.
    pub fn click(&mut self, g: &Group, verb: Verb, now: Instant) -> bool {
        if refusal(g, verb).is_some() {
            return false;
        }
        if !self.is_armed(&g.key, verb, now) {
            // Clicked, so the pointer rests on it.
            self.armed = Some(Armed { key: g.key.clone(), verb, since: None });
            return false;
        }
        self.armed = None;
        self.run(g, verb, now);
        true
    }

    fn run(&mut self, g: &Group, verb: Verb, now: Instant) {
        let (key, name) = (g.key.clone(), g.name.clone());
        let pids: Vec<u32> = g.pids().collect();
        let working = match verb {
            Verb::Restart => "Перезапускаю…",
            Verb::End => "Прошу завершиться…",
            Verb::Kill => "Убиваю…",
        };
        self.status.insert(key.clone(), Status::Working(working.into()));
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        let restart = g.restart.clone();
        let job = move || {
            let out = match (verb, restart) {
                (Verb::Restart, Restart::UserUnit(unit)) => match act::restart_user_unit(&unit) {
                    Ok(()) => Outcome::Done(key, format!("{name} перезапускается")),
                    Err(why) => Outcome::Failed(key, format!("Не перезапустилась: {why}")),
                },
                (Verb::Restart, Restart::Relaunch { argv, .. }) => match end(&pids, Signal::End) {
                    Ok(()) => Outcome::Relaunch(key, argv),
                    Err(why) => Outcome::Failed(key, why),
                },
                (v, _) => match end(&pids, if v == Verb::Kill { Signal::Kill } else { Signal::End }) {
                    Ok(()) => Outcome::Done(key, format!("{name} завершена")),
                    Err(why) => Outcome::Failed(key, why),
                },
            };
            let _ = tx.send(out);
            wake();
        };
        if let Err(err) = std::thread::Builder::new().name("monitor-act".into()).spawn(job) {
            tracing::warn!(%err, "monitor: no thread for an act");
            self.status.insert(g.key.clone(), Status::Failed("Не вышло: системе не хватает потоков".into(), now));
        }
    }

    /// Ask Помощник `question`, typed into a new chat in `cwd` for the user
    /// to finish or send. Помощник lives in the compositor.
    pub fn ask(&mut self, key: &str, question: String, cwd: Option<String>) {
        let (tx, wake, key) = (self.tx.clone(), self.wake.clone(), key.to_string());
        let job = move || {
            let asked = nova_ipc::Client::connect().and_then(|mut c| c.act(&nova_ipc::Request::Ask { question, cwd }));
            let out = match asked {
                Ok(()) => Outcome::Done(key, "Вопрос в Помощнике — допиши или отправь".into()),
                Err(err) => {
                    tracing::warn!(%err, "monitor: cannot ask Помощник");
                    Outcome::Failed(key, "Помощник недоступен".into())
                }
            };
            let _ = tx.send(out);
            wake();
        };
        if let Err(err) = std::thread::Builder::new().name("monitor-ask".into()).spawn(job) {
            tracing::warn!(%err, "monitor: no thread to ask Помощник");
        }
    }

    /// Take in finished acts at `now`; the programs to start again.
    pub fn pump(&mut self, now: Instant) -> Vec<Vec<String>> {
        let mut relaunch = Vec::new();
        for out in self.rx.try_iter() {
            match out {
                Outcome::Done(key, text) => {
                    self.status.insert(key, Status::Done(text, now));
                }
                Outcome::Failed(key, text) => {
                    self.status.insert(key, Status::Failed(text, now));
                }
                Outcome::Relaunch(key, argv) => {
                    self.status.insert(key, Status::Done("Запускаю снова…".into(), now));
                    relaunch.push(argv);
                }
            }
        }
        self.status.retain(|_, s| match s {
            Status::Working(_) => true,
            Status::Done(_, at) | Status::Failed(_, at) => now.duration_since(*at) < NOTE_FOR,
        });
        if self.armed.as_ref().is_some_and(|a| a.since.is_some_and(|at| now.duration_since(at) >= ARM_FOR)) {
            self.armed = None;
        }
        relaunch
    }

    /// When a line or an armed button goes away by itself.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let notes = self.status.values().filter_map(|s| match s {
            Status::Done(_, at) | Status::Failed(_, at) => Some(*at + NOTE_FOR),
            Status::Working(_) => None,
        });
        notes.chain(self.armed.as_ref().and_then(|a| a.since).map(|at| at + ARM_FOR)).filter(|at| *at > now).min()
    }
}

/// Send `signal` to `pids` and wait until all of them are gone.
fn end(pids: &[u32], signal: Signal) -> Result<(), String> {
    if act::signal(pids, signal) == 0 {
        return Err("Не вышло: процесс не принимает сигнал (нет прав или его уже нет)".into());
    }
    for &pid in pids {
        if let Err(err) = act::wait_gone(pid) {
            tracing::warn!(%err, pid, "monitor: cannot wait for a process");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::procs::Kind;

    fn group(restart: Restart, own: bool) -> Group {
        Group {
            key: "k".into(),
            name: "Chrome".into(),
            kind: Kind::App,
            unit: String::new(),
            starter: String::new(),
            cwd: None,
            procs: Vec::new(),
            head: 0,
            restart,
            own,
            cpu: 0.0,
            rss: 0,
            read: 0.0,
            write: 0.0,
            threads: 1,
        }
    }

    #[test]
    fn the_first_click_arms_the_second_acts() {
        let mut a = Acts::new(std::sync::Arc::new(|| {}));
        let g = group(Restart::No, true);
        let t = Instant::now();
        assert!(!a.click(&g, Verb::End, t), "armed, not done");
        a.hover(None, t);
        assert!(a.is_armed("k", Verb::End, t + Duration::from_secs(1)));
        assert!(!a.is_armed("k", Verb::End, t + ARM_FOR), "it cools down");
        let late = t + ARM_FOR + Duration::from_secs(1);
        assert!(!a.click(&g, Verb::End, late), "too late: armed again");
        a.hover(None, late);
        assert_eq!(a.next(late), Some(late + ARM_FOR));
    }

    #[test]
    fn resting_on_the_armed_button_holds_it() {
        let mut a = Acts::new(std::sync::Arc::new(|| {}));
        let g = group(Restart::No, true);
        let t = Instant::now();
        assert!(!a.click(&g, Verb::End, t));
        // An agent looks for a while with its pointer on the button.
        a.hover(Some(("k", Verb::End)), t + Duration::from_secs(2));
        let later = t + ARM_FOR * 3;
        assert!(a.is_armed("k", Verb::End, later), "held while the pointer rests on it");
        assert_eq!(a.next(later), None, "nothing to wake for while it is held");
        a.pump(later);
        assert!(a.is_armed("k", Verb::End, later), "the pump keeps it too");
        // On another button it is not held: the wait starts.
        a.hover(Some(("k", Verb::Kill)), later);
        assert!(!a.is_armed("k", Verb::End, later + ARM_FOR));
        // Back in time: held again; too late: it stays cooled.
        a.hover(Some(("k", Verb::End)), later + Duration::from_secs(1));
        assert!(a.is_armed("k", Verb::End, later + ARM_FOR * 2));
        a.hover(None, later + ARM_FOR * 2);
        a.hover(Some(("k", Verb::End)), later + ARM_FOR * 3);
        assert!(!a.is_armed("k", Verb::End, later + ARM_FOR * 3));
    }

    #[test]
    fn what_cannot_be_done_says_why() {
        assert!(refusal(&group(Restart::Session, true), Verb::End).is_some());
        assert!(refusal(&group(Restart::Root("cups.service".into()), false), Verb::Kill).is_some());
        assert!(refusal(&group(Restart::No, true), Verb::Restart).is_some());
        assert_eq!(refusal(&group(Restart::No, true), Verb::End), None, "an agent may be ended");
        assert_eq!(refusal(&group(Restart::UserUnit("pipewire.service".into()), true), Verb::Restart), None);
        let mut a = Acts::new(std::sync::Arc::new(|| {}));
        assert!(!a.click(&group(Restart::Session, true), Verb::End, Instant::now()));
        assert!(a.armed.is_none(), "a refused button does not arm");
    }
}
