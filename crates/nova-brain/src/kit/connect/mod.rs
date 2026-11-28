// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Подключения» of «Настроить»: a service of the user's own the agents
//! reach through a program on this computer — Telegram first, through
//! `tg` ([`tg`]) — connected by the person in steps the window shows,
//! with no terminal: «Подключить», the app key once, the QR code scanned
//! with the phone, the cloud password if there is one, done.
//!
//! The service's program does the signing in ([`Connector`]): this side
//! shows its steps ([`protocol::Step`]) and hands it what the person typed
//! ([`protocol::Answer`]); no secret is kept here. The program runs on a
//! thread of its own for as long as the person takes — there is no time
//! limit, a QR code is renewed by the program — and ends with «Отмена»,
//! the page or the window. Whether the service is connected is asked when
//! the tab is shown, on a thread; nothing runs while the page is closed.

pub mod protocol;
pub mod tg;

use super::run::{Run, Runs};
use crate::BrainApp;
use protocol::{Account, Answer, Status, Step};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// A service's program: how it is, how one connects it, how it is let go.
/// Every call may block (the program, the network): called on a thread.
pub trait Connector: Send + Sync {
    fn status(&self) -> Result<Status, String>;
    /// Start connecting; `heard` gets each step on the program's thread.
    fn start(&self, heard: Box<dyn Fn(Step) + Send>) -> std::io::Result<Box<dyn Flow>>;
    fn disconnect(&self) -> Result<(), String>;
}

/// A connecting going on.
pub trait Flow: Send {
    fn answer(&mut self, answer: &Answer) -> std::io::Result<()>;
    /// End it; nothing it got so far is kept.
    fn cancel(&mut self);
}

/// What the threads say; a connecting's words carry its run: one called off is no news.
enum Msg {
    Status(Result<Status, String>),
    Started(Run, std::io::Result<Box<dyn Flow>>),
    Step(Run, Step),
    Disconnected(Result<(), String>),
}

/// The steps shown while connecting.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    /// What the program asks now; `None` while it starts.
    pub step: Option<Step>,
    /// What was wrong with the last answer: the field and why.
    pub wrong: Option<(String, String)>,
    /// An answer went and its step has not come yet.
    pub waiting: bool,
    /// How tall the window drew the steps last: the page's scroll stays within them.
    pub height: f32,
}

/// Telegram's connection, as the tab shows it.
pub struct Connect {
    connector: Arc<dyn Connector>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// What was found; `None` before the first answer.
    pub status: Option<Result<Status, String>>,
    pub checking: bool,
    /// Connecting: its steps; `None` when not.
    pub sheet: Option<Sheet>,
    /// The connectings: only the live one's (the sheet's) words are taken in.
    runs: Runs,
    flow: Option<Box<dyn Flow>>,
    /// «Отключить» pressed once: the next press disconnects.
    pub armed: bool,
    pub disconnecting: bool,
}

impl Default for Connect {
    fn default() -> Self {
        Self::with(Arc::new(tg::Tg))
    }
}

impl Connect {
    pub fn with(connector: Arc<dyn Connector>) -> Self {
        let (tx, rx) = channel();
        let (status, sheet, flow, runs) = (None, None, None, Runs::default());
        Connect { connector, tx, rx, status, checking: false, sheet, runs, flow, armed: false, disconnecting: false }
    }

    /// The account connected, when it is.
    pub fn account(&self) -> Option<&Account> {
        match &self.status {
            Some(Ok(s)) if s.session => s.user.as_ref(),
            _ => None,
        }
    }

    /// The page closes: a connecting going on ends.
    pub fn close(&mut self) {
        if let Some(mut f) = self.flow.take() {
            f.cancel();
        }
        self.sheet = None;
        self.runs.end();
        self.armed = false;
    }
}

impl BrainApp {
    /// Ask whether Telegram is connected (the tab is shown), unless asked already.
    pub fn connect_check(&mut self) {
        let c = &mut self.projects.kit.connect;
        if c.checking || c.sheet.is_some() {
            return;
        }
        c.checking = true;
        let (tx, connector) = (c.tx.clone(), c.connector.clone());
        let spawned = nova_jobs::spawn("nova-brain-connect-status", self.wake.clone(), move || {
            let _ = tx.send(Msg::Status(connector.status()));
        });
        if let Err(err) = spawned {
            self.projects.kit.connect.checking = false;
            self.projects.kit.connect.status = Some(Err(err.to_string()));
        }
    }

    /// «Подключить»: the program starts and says its first step.
    pub fn connect_start(&mut self) {
        let c = &mut self.projects.kit.connect;
        if c.sheet.is_some() {
            return;
        }
        c.sheet = Some(Sheet::default());
        c.armed = false;
        // The steps start at their top, whatever the list was scrolled to.
        self.projects.kit.scroll = 0.0;
        let (tx, connector, wake, run) = (c.tx.clone(), c.connector.clone(), self.wake.clone(), c.runs.start());
        // A job until the program says its first step; after it the person
        // takes as long as they like, and each step wakes the window.
        let spawned = nova_jobs::spawn("nova-brain-connect-start", wake.clone(), move || {
            let (steps, news) = (tx.clone(), wake.clone());
            let heard = nova_jobs::first_word(&wake, move |step| {
                let _ = steps.send(Msg::Step(run, step));
                news();
            });
            let _ = tx.send(Msg::Started(run, connector.start(Box::new(heard))));
        });
        if let Err(err) = spawned {
            self.projects.kit.connect.sheet = Some(Sheet { step: Some(Step::Failed(err.to_string())), ..Sheet::default() });
        }
    }

    /// The person's answer to the step shown.
    pub fn connect_answer(&mut self, answer: Answer) {
        let c = &mut self.projects.kit.connect;
        let (Some(flow), Some(sheet)) = (c.flow.as_mut(), c.sheet.as_mut()) else { return };
        match flow.answer(&answer) {
            Ok(()) => {
                sheet.waiting = !matches!(answer, Answer::Use(_));
                sheet.wrong = None;
            }
            Err(err) => sheet.step = Some(Step::Failed(err.to_string())),
        }
    }

    /// «Отмена», or «Готово» after it connected: the steps close and the tab asks again.
    pub fn connect_close(&mut self) {
        let c = &mut self.projects.kit.connect;
        let connected = matches!(c.sheet.as_ref().and_then(|s| s.step.as_ref()), Some(Step::Done(_)));
        c.close();
        if connected || c.status.is_none() {
            self.connect_check();
        }
    }

    /// «Отключить»: the first press asks, the second ends the session here.
    pub fn connect_disconnect(&mut self) {
        let c = &mut self.projects.kit.connect;
        if !std::mem::take(&mut c.armed) {
            c.armed = true;
            return;
        }
        if c.disconnecting {
            return;
        }
        c.disconnecting = true;
        let (tx, connector) = (c.tx.clone(), c.connector.clone());
        let spawned = nova_jobs::spawn("nova-brain-connect-off", self.wake.clone(), move || {
            let _ = tx.send(Msg::Disconnected(connector.disconnect()));
        });
        if let Err(err) = spawned {
            self.projects.kit.connect.disconnecting = false;
            self.status = Some(err.to_string());
        }
    }

    /// Take in what the program and the checks said; true when anything did.
    pub(crate) fn take_connect(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.projects.kit.connect.rx.try_recv() {
            changed = true;
            let c = &mut self.projects.kit.connect;
            match msg {
                Msg::Status(s) => {
                    c.checking = false;
                    c.status = Some(s);
                }
                Msg::Started(run, Ok(flow)) if c.runs.is_live(run) && c.sheet.is_some() => c.flow = Some(flow),
                // Closed while it started (and maybe started again): it ends at once.
                Msg::Started(_, Ok(mut flow)) => flow.cancel(),
                Msg::Started(run, Err(err)) if c.runs.is_live(run) => {
                    if let Some(sheet) = c.sheet.as_mut() {
                        sheet.step = Some(Step::Failed(err.to_string()));
                    }
                }
                Msg::Started(_, Err(_)) => {}
                Msg::Step(run, step) if c.runs.is_live(run) => c.heard(step),
                Msg::Step(..) => {}
                Msg::Disconnected(done) => {
                    c.disconnecting = false;
                    if let Err(why) = done {
                        self.status = Some(why);
                    }
                    self.projects.kit.connect.status = None;
                    self.connect_check();
                }
            }
        }
        changed
    }
}

impl Connect {
    fn heard(&mut self, step: Step) {
        let Some(sheet) = self.sheet.as_mut() else { return };
        sheet.waiting = false;
        match step {
            Step::Wrong { field, message } => sheet.wrong = Some((field, message)),
            Step::Done(account) => {
                self.flow = None;
                self.status = Some(Ok(Status { app_keys: true, session: true, user: Some(account.clone()), ..Status::default() }));
                sheet.step = Some(Step::Done(account));
            }
            Step::Failed(why) => {
                self.flow = None;
                sheet.step = Some(Step::Failed(why));
            }
            step => sheet.step = Some(step),
        }
    }
}

#[cfg(test)]
mod tests;
