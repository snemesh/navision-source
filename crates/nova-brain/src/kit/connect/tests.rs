// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The connecting as the window drives it, with a stand-in for `tg`.

use super::protocol::{Account, Answer, Status, Step, Way};
use super::{Connector, Flow};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// A program that says `script[n]` after the n-th answer (the first at start).
#[derive(Default)]
struct Fake {
    script: Vec<Vec<Step>>,
    status: Status,
    /// What each run (numbered from 0 as started) was answered.
    answers: Arc<Mutex<Vec<(usize, Answer)>>>,
    /// The runs cancelled.
    cancelled: Arc<Mutex<Vec<usize>>>,
    runs: AtomicUsize,
    /// The first run, held: it says it began, waits to be let go, then says `late` and starts.
    held: Option<Mutex<(Sender<()>, Receiver<()>)>>,
    late: Vec<Step>,
}

struct FakeFlow {
    run: usize,
    heard: Box<dyn Fn(Step) + Send>,
    next: std::vec::IntoIter<Vec<Step>>,
    answers: Arc<Mutex<Vec<(usize, Answer)>>>,
    cancelled: Arc<Mutex<Vec<usize>>>,
}

impl Connector for Fake {
    fn status(&self) -> Result<Status, String> {
        Ok(self.status.clone())
    }
    fn start(&self, heard: Box<dyn Fn(Step) + Send>) -> std::io::Result<Box<dyn Flow>> {
        let run = self.runs.fetch_add(1, Ordering::SeqCst);
        let mut next = self.script.clone().into_iter();
        match self.held.as_ref().filter(|_| run == 0) {
            Some(held) => {
                let held = held.lock().unwrap();
                held.0.send(()).unwrap();
                held.1.recv().unwrap();
                self.late.iter().cloned().for_each(&heard);
                next = Vec::new().into_iter();
            }
            None => next.next().into_iter().flatten().for_each(&heard),
        }
        Ok(Box::new(FakeFlow { run, heard, next, answers: self.answers.clone(), cancelled: self.cancelled.clone() }))
    }
    fn disconnect(&self) -> Result<(), String> {
        Ok(())
    }
}

impl Flow for FakeFlow {
    fn answer(&mut self, answer: &Answer) -> std::io::Result<()> {
        self.answers.lock().unwrap().push((self.run, answer.clone()));
        self.next.next().into_iter().flatten().for_each(&self.heard);
        Ok(())
    }
    fn cancel(&mut self) {
        self.cancelled.lock().unwrap().push(self.run);
    }
}

/// What the stand-in was answered, and which runs were cancelled.
type Heard = (Arc<Mutex<Vec<(usize, Answer)>>>, Arc<Mutex<Vec<usize>>>);

fn app_with(fake: Fake) -> (crate::BrainApp, Heard) {
    let (answers, cancelled) = (fake.answers.clone(), fake.cancelled.clone());
    let mut a = crate::tests::app();
    a.projects.kit.connect = super::Connect::with(Arc::new(fake));
    (a, (answers, cancelled))
}

fn shown(a: &crate::BrainApp) -> Option<Step> {
    a.projects.kit.connect.sheet.as_ref().and_then(|s| s.step.clone())
}

fn me() -> Account {
    Account { name: "владелец".into(), username: "demo".into(), device: "demo-telegram · build-node".into() }
}

#[test]
fn app_key_then_qr_then_password_then_connected() {
    let qr = Step::Qr { url: "tg://login?token=a".into(), modules: vec![vec![true]] };
    let script = vec![
        vec![Step::AppKeys],
        vec![qr.clone()],
        vec![Step::Password { hint: "кот".into() }],
        vec![Step::Wrong { field: "password".into(), message: "неверный пароль".into() }],
        vec![Step::Done(me())],
    ];
    let (mut a, (answers, _)) = app_with(Fake { script, ..Fake::default() });
    a.connect_start();
    a.rest();
    assert_eq!(shown(&a), Some(Step::AppKeys));
    a.connect_answer(Answer::AppKeys { api_id: "1".into(), api_hash: "a".repeat(32) });
    a.rest();
    assert_eq!(shown(&a), Some(qr), "the QR code to scan");
    a.connect_answer(Answer::Password("x".into()));
    a.rest();
    assert!(matches!(shown(&a), Some(Step::Password { .. })));
    a.connect_answer(Answer::Password("wrong".into()));
    a.rest();
    let sheet = a.projects.kit.connect.sheet.clone().unwrap();
    assert_eq!(sheet.wrong, Some(("password".into(), "неверный пароль".into())), "said, and asked again");
    assert!(matches!(sheet.step, Some(Step::Password { .. })));
    a.connect_answer(Answer::Password("secret".into()));
    a.rest();
    assert_eq!(shown(&a), Some(Step::Done(me())));
    assert_eq!(a.projects.kit.connect.account(), Some(&me()), "the tab shows it connected at once");
    assert_eq!(answers.lock().unwrap().len(), 4);
    a.connect_close();
    a.rest();
    assert!(a.projects.kit.connect.sheet.is_none());
}

#[test]
fn closing_the_page_cancels_and_a_late_start_is_cancelled_too() {
    let (mut a, (_, cancelled)) = app_with(Fake { script: vec![vec![Step::AppKeys]], ..Fake::default() });
    a.connect_start();
    a.rest();
    a.connect_answer(Answer::Use(Way::Phone));
    assert!(!a.projects.kit.connect.sheet.as_ref().unwrap().waiting, "switching the way waits for nothing");
    a.close_kit();
    assert_eq!(*cancelled.lock().unwrap(), [0], "the page closed: the program ends");
    assert!(a.projects.kit.connect.sheet.is_none());
}

#[test]
fn the_tab_asks_how_it_is_and_disconnect_takes_two_presses() {
    let status = Status { app_keys: true, session: true, user: Some(me()), ..Status::default() };
    let (mut a, _) = app_with(Fake { status, ..Fake::default() });
    a.connect_check();
    a.rest();
    assert_eq!(a.projects.kit.connect.account().map(|u| u.username.as_str()), Some("demo"));
    a.connect_disconnect();
    assert!(a.projects.kit.connect.armed && !a.projects.kit.connect.disconnecting, "the first press asks");
    a.connect_disconnect();
    a.rest();
    assert!(!a.projects.kit.connect.armed && !a.projects.kit.connect.disconnecting);
}

/// «Подключить», «Отмена», «Подключить» before the first run said it started
/// (#1593): the first run is not the new sheet's — it is cancelled, what it
/// says is not shown, answers and «Отмена» go to the second run.
#[test]
fn a_run_cancelled_before_it_started_stays_out_of_the_next_one() {
    let (began, wait) = channel();
    let (go, held) = channel();
    let late = vec![Step::Failed("the first run's end".into())];
    let fake = Fake { script: vec![vec![Step::AppKeys], vec![Step::Phone]], held: Some(Mutex::new((began, held))), late, ..Fake::default() };
    let (mut a, (answers, cancelled)) = app_with(fake);
    a.connect_start();
    wait.recv().unwrap();
    a.connect_close();
    a.connect_start();
    go.send(()).unwrap();
    a.rest();
    assert_eq!(shown(&a), Some(Step::AppKeys), "the second run's step, not the first's");
    assert_eq!(*cancelled.lock().unwrap(), [0], "the first run ended once it started");
    a.connect_answer(Answer::AppKeys { api_id: "1".into(), api_hash: "a".repeat(32) });
    a.rest();
    assert_eq!(answers.lock().unwrap().iter().map(|(run, _)| *run).collect::<Vec<_>>(), [1], "the answer went to the second run");
    assert_eq!(shown(&a), Some(Step::Phone));
    a.connect_close();
    assert_eq!(*cancelled.lock().unwrap(), [0, 1], "«Отмена» reaches the second run");
}
