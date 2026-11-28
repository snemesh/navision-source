// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.novaos.Wifi1` object and the thread that does its work. A call
//! only hands a job to that thread and awaits the answer, so zbus keeps
//! serving the bus while a join waits on the radio; the thread asks polkit
//! about the caller, then the [`Backend`]. Jobs are done one at a time; a
//! second join while one is under way is refused as `Busy`. With nothing to
//! do for [`IDLE`], the thread gives up the bus name and the service ends:
//! D-Bus starts it again on the next call.

use crate::{
    backend::{Backend, Fail, JoinRequest},
    polkit::Authority,
};
use nova_wifi::{action, encode_found, Refusal};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    time::Duration,
};
use zbus::message::Header;
use zeroize::Zeroizing;

/// The service ends after this long with no call.
pub const IDLE: Duration = Duration::from_secs(10);

/// The service's errors on the bus: `org.novaos.Wifi1.Error.<Refusal>`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.novaos.Wifi1.Error")]
pub enum WifiError {
    #[zbus(error)]
    ZBus(zbus::Error),
    WrongPassword(String),
    NotFound(String),
    NoAddress(String),
    Timeout(String),
    Unsupported(String),
    NotAllowed(String),
    Busy(String),
    NoWifi(String),
    Failed(String),
}

impl From<Fail> for WifiError {
    fn from(f: Fail) -> Self {
        let m = f.message;
        match f.refusal {
            Refusal::WrongPassword => WifiError::WrongPassword(m),
            Refusal::NotFound => WifiError::NotFound(m),
            Refusal::NoAddress => WifiError::NoAddress(m),
            Refusal::Timeout => WifiError::Timeout(m),
            Refusal::Unsupported => WifiError::Unsupported(m),
            Refusal::NotAllowed => WifiError::NotAllowed(m),
            Refusal::Busy => WifiError::Busy(m),
            Refusal::NoWifi => WifiError::NoWifi(m),
            Refusal::Failed => WifiError::Failed(m),
        }
    }
}

/// What a call asks of the thread.
pub enum Ask {
    Scan,
    Join(JoinRequest),
    Forget(String),
}

impl Ask {
    fn action(&self) -> &'static str {
        match self {
            Ask::Scan => action::SCAN,
            Ask::Join(_) => action::JOIN,
            Ask::Forget(_) => action::FORGET,
        }
    }
}

pub struct Job {
    pub ask: Ask,
    /// The caller's unique name on the bus, for polkit.
    pub sender: String,
    pub reply: async_channel::Sender<Result<String, Fail>>,
}

/// The object on the bus.
pub struct Wifi {
    /// A `Mutex` only because `Sender` is not `Sync`; sends never wait.
    jobs: Mutex<Sender<Job>>,
    /// A join is under way.
    joining: Arc<AtomicBool>,
}

impl Wifi {
    pub fn new(jobs: Sender<Job>, joining: Arc<AtomicBool>) -> Self {
        Self { jobs: Mutex::new(jobs), joining }
    }

    async fn ask(&self, ask: Ask, hdr: &Header<'_>) -> Result<String, WifiError> {
        let sender = hdr.sender().map(|s| s.as_str().to_owned()).ok_or_else(|| WifiError::NotAllowed("no caller".into()))?;
        let (reply, answer) = async_channel::bounded(1);
        let gone = || WifiError::Failed("the service is stopping".into());
        self.jobs.lock().map_err(|_| gone())?.send(Job { ask, sender, reply }).map_err(|_| gone())?;
        answer.recv().await.map_err(|_| gone())?.map_err(WifiError::from)
    }
}

#[zbus::interface(name = "org.novaos.Wifi1")]
impl Wifi {
    /// Searches; the networks in range, as JSON.
    async fn scan(&self, #[zbus(header)] hdr: Header<'_>) -> Result<String, WifiError> {
        self.ask(Ask::Scan, &hdr).await
    }

    /// Joins `ssid` and answers once the computer has an address on it.
    async fn join(&self, ssid: String, password: String, hidden: bool, #[zbus(header)] hdr: Header<'_>) -> Result<(), WifiError> {
        let password = Zeroizing::new(password);
        if self.joining.swap(true, Ordering::SeqCst) {
            return Err(Fail::plain(Refusal::Busy).into());
        }
        let done = self.ask(Ask::Join(JoinRequest { ssid, password, hidden }), &hdr).await;
        self.joining.store(false, Ordering::SeqCst);
        done.map(drop)
    }

    /// Forgets a network NovaOS saved.
    async fn forget(&self, ssid: String, #[zbus(header)] hdr: Header<'_>) -> Result<(), WifiError> {
        self.ask(Ask::Forget(ssid), &hdr).await.map(drop)
    }
}

/// Does one job: polkit first, then the backend.
fn handle(backend: &mut dyn Backend, authority: &dyn Authority, job: Job) {
    let answer = match authority.allowed(&job.sender, job.ask.action()) {
        Err(err) => {
            tracing::warn!(%err, "cannot ask polkit");
            Err(Fail::new(Refusal::NotAllowed, format!("polkit не отвечает: {err}")))
        }
        Ok(false) => Err(Fail::plain(Refusal::NotAllowed)),
        Ok(true) => match &job.ask {
            Ask::Scan => backend.scan().map(|found| encode_found(&found)),
            Ask::Join(req) => backend.join(req).map(|()| String::new()),
            Ask::Forget(ssid) => backend.forget(ssid).map(|()| String::new()),
        },
    };
    if let Err(f) = &answer {
        tracing::info!(action = job.ask.action(), refusal = f.refusal.name(), message = %f.message, "refused");
    }
    let _ = job.reply.send_blocking(answer);
}

/// The worker: jobs one by one until [`IDLE`] passes with none; then
/// `let_go` gives up the bus name, the jobs that came meanwhile are done,
/// and it returns.
pub fn work(mut backend: Box<dyn Backend>, authority: Box<dyn Authority>, jobs: Receiver<Job>, idle: Duration, let_go: impl FnOnce()) {
    loop {
        match jobs.recv_timeout(idle) {
            Ok(job) => handle(backend.as_mut(), authority.as_ref(), job),
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
    let_go();
    for job in jobs.try_iter() {
        handle(backend.as_mut(), authority.as_ref(), job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backend::fake::{Fake, PASSWORD}, polkit::AllowAll};
    use std::sync::mpsc;
    use zbus::DBusError;

    struct DenyJoin;
    impl Authority for DenyJoin {
        fn allowed(&self, _sender: &str, action: &str) -> Result<bool, String> {
            Ok(action == action::SCAN)
        }
    }

    fn run(authority: Box<dyn Authority>, asks: Vec<Ask>) -> Vec<Result<String, Fail>> {
        let (tx, rx) = mpsc::channel();
        let mut answers = Vec::new();
        for ask in asks {
            let (reply, answer) = async_channel::bounded(1);
            tx.send(Job { ask, sender: ":1.42".into(), reply }).unwrap();
            answers.push(answer);
        }
        let let_go = Arc::new(AtomicBool::new(false));
        let flag = let_go.clone();
        work(Box::new(Fake::new()), authority, rx, Duration::from_millis(20), move || flag.store(true, Ordering::SeqCst));
        assert!(let_go.load(Ordering::SeqCst), "idle: the bus name is given up");
        drop(tx);
        answers.iter().map(|a| a.recv_blocking().unwrap()).collect()
    }

    fn join(ssid: &str, password: &str) -> Ask {
        Ask::Join(JoinRequest { ssid: ssid.into(), password: Zeroizing::new(password.into()), hidden: false })
    }

    #[test]
    fn jobs_are_done_in_order_then_the_service_lets_go() {
        let got = run(Box::new(AllowAll), vec![Ask::Scan, join("Дом‑5G", "bad-pass-1"), join("Дом‑5G", PASSWORD), Ask::Forget("Дом‑5G".into())]);
        let found = nova_wifi::decode_found(got[0].as_ref().unwrap()).unwrap();
        assert_eq!(found[0].ssid, "Nova Studio");
        assert_eq!(got[1].as_ref().unwrap_err().refusal, Refusal::WrongPassword);
        assert!(got[2].is_ok() && got[3].is_ok());
    }

    #[test]
    fn polkit_decides_before_anything_is_done() {
        let got = run(Box::new(DenyJoin), vec![Ask::Scan, join("Дом‑5G", PASSWORD)]);
        assert!(got[0].is_ok());
        assert_eq!(got[1].as_ref().unwrap_err().refusal, Refusal::NotAllowed);
    }

    #[test]
    fn errors_on_the_bus_are_named_by_their_refusal() {
        for r in Refusal::ALL {
            let e = WifiError::from(Fail::plain(r));
            assert_eq!(e.name().as_str(), r.error_name(), "{r:?}");
            assert_eq!(e.description(), Some(r.words()));
        }
    }
}
