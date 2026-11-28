// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Echo cancellation for «Разговор»: while a conversation records, what the
//! speakers play is taken out of the microphone, so the assistant does not
//! hear itself and the user can talk over it.
//!
//! The cancelling is done inside the audio graph, where playback and
//! capture share one clock: a reference that travels another way (another
//! process, chunks stamped on arrival) cancels only a few dB. A
//! [`Canceller`] is the adapter that runs it — PipeWire's echo-cancel
//! module in a helper process of its own ([`pipewire`]). [`session`] runs
//! one for a session that asks for it: the session records from the
//! canceller's source (the session manager links the recorder to the plain
//! microphone until that source exists, and back if it goes away), speech
//! plays into its sink when the mode wants that ([`SpeechTarget`]), and the
//! window and the session are told whether the echo is cancelled
//! ([`EchoStatus`]). The helper starts with the session and is killed with
//! it; each session's has nodes of its own, so one replacing another never
//! meets the old one's going. Dictation never starts one.

pub mod pipewire;

use nova_voice::{Echo, EchoStatus, Event};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::watch;

/// Where a session records from and speech plays to while a canceller runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Route {
    /// The node the recorder targets: the cancelled microphone.
    pub capture: Option<String>,
    /// The node speech plays into, when the canceller takes its reference
    /// from its own sink; `None`: the default output, as always.
    pub playback: Option<String>,
}

/// What cancels the echo. `session` tells one session's canceller from
/// another's: the one it replaces may still be going away.
pub trait Canceller: Send + Sync {
    /// The nodes session `session` uses while `mode` runs.
    fn route(&self, mode: Echo, session: u64) -> Route;
    /// Starts cancelling in `mode` for `session` (called on the session's
    /// runtime). Dropping the helper stops it and leaves nothing behind.
    fn spawn(&self, mode: Echo, session: u64) -> Result<Box<dyn Helper>, String>;
}

/// A running canceller.
pub trait Helper: Send {
    /// Resolves when it ends by itself; why, for the log.
    fn ended(&mut self) -> Pin<Box<dyn Future<Output = String> + Send + '_>>;
}

/// The sink speech plays into while a sink-mode canceller runs: set by the
/// session that runs it, read by the speech player for each piece.
#[derive(Clone, Default)]
pub struct SpeechTarget(Arc<Mutex<Option<String>>>);

impl SpeechTarget {
    pub fn get(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Speech goes to `target` until the guard is dropped.
    fn set(&self, target: Option<String>) -> Restore {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = target;
        Restore(self.clone())
    }
}

/// Sends speech back to the default output when dropped.
struct Restore(SpeechTarget);
impl Drop for Restore {
    fn drop(&mut self) {
        *self.0 .0.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

/// How long a helper must live to count as started: a missing module, a
/// missing plugin or no PipeWire end it well before.
pub const SETTLE: Duration = Duration::from_millis(400);

/// One session's canceller: the node to record from, the task that runs
/// the helper (dropping it, with the session, kills the helper), and
/// whether the echo is cancelled (`None` until it is known).
pub struct Cancelling {
    pub capture: Option<String>,
    pub task: Pin<Box<dyn Future<Output = ()> + Send>>,
    pub status: watch::Receiver<Option<EchoStatus>>,
}

/// The sessions' cancellers so far, for the next one's own nodes.
static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// The canceller for a session asking for `mode`; `None` for dictation.
pub fn session(canceller: Arc<dyn Canceller>, mode: Echo, speech: SpeechTarget, events: mpsc::Sender<Event>) -> Option<Cancelling> {
    if mode.is_off() {
        return None;
    }
    let session = SESSIONS.fetch_add(1, Ordering::Relaxed);
    let route = canceller.route(mode, session);
    let capture = route.capture.clone();
    let (told, status) = watch::channel(None);
    let say = Say { events, status: told };
    Some(Cancelling { capture, task: Box::pin(run(canceller, mode, session, route, speech, say, SETTLE)), status })
}

/// Where whether the echo is cancelled goes: the window (as an event) and the session.
struct Say {
    events: mpsc::Sender<Event>,
    status: watch::Sender<Option<EchoStatus>>,
}

impl Say {
    fn say(&self, status: EchoStatus) {
        let _ = self.events.send(Event::Echo(status));
        self.status.send_replace(Some(status));
    }
}

/// Starts the helper of `session` in `mode`, says whether the echo is
/// cancelled, and says so again if the helper stops. Speech goes to the
/// canceller's sink only while it runs.
async fn run(canceller: Arc<dyn Canceller>, mode: Echo, session: u64, route: Route, speech: SpeechTarget, say: Say, settle: Duration) {
    let say = |status| say.say(status);
    let mut helper = match canceller.spawn(mode, session) {
        Ok(helper) => helper,
        Err(why) => {
            tracing::warn!(%why, "vox: no echo cancelling, the text filter alone tells the speakers apart");
            return say(EchoStatus::TextOnly);
        }
    };
    if let Ok(why) = tokio::time::timeout(settle, helper.ended()).await {
        tracing::warn!(%why, "vox: the echo canceller did not start");
        return say(EchoStatus::TextOnly);
    }
    let _speech = speech.set(route.playback);
    tracing::info!(?mode, "vox: echo cancelled");
    say(EchoStatus::Cancelled);
    let why = helper.ended().await;
    tracing::warn!(%why, "vox: the echo canceller stopped");
    drop(_speech);
    say(EchoStatus::TextOnly);
}

#[cfg(test)]
mod tests {
    //! The canceller's run is watched by what it says (`Event::Echo` on the
    //! channel), not by a clock: its fake helper ends when the test tells
    //! it to, so a loaded machine that holds the runtime's thread past any
    //! deadline sees the same order of events (#1156).

    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// A canceller whose helpers end when told (all of them, the ones
    /// spawned after too), and count their drops (the real helper is
    /// killed on drop), and the sessions they were spawned for.
    struct Fake {
        fail: bool,
        end: watch::Sender<bool>,
        dropped: Arc<AtomicUsize>,
        spawned: Arc<Mutex<Vec<u64>>>,
    }
    struct FakeHelper {
        end: watch::Receiver<bool>,
        dropped: Arc<AtomicUsize>,
    }
    impl Helper for FakeHelper {
        fn ended(&mut self) -> Pin<Box<dyn Future<Output = String> + Send + '_>> {
            Box::pin(async move {
                let _ = self.end.wait_for(|ended| *ended).await;
                "exited with status 1".to_string()
            })
        }
    }
    impl Drop for FakeHelper {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl Canceller for Fake {
        fn route(&self, mode: Echo, _: u64) -> Route {
            Route { capture: Some("aec-source".into()), playback: (mode == Echo::Sink).then(|| "aec-sink".into()) }
        }
        fn spawn(&self, _: Echo, session: u64) -> Result<Box<dyn Helper>, String> {
            self.spawned.lock().unwrap().push(session);
            if self.fail {
                return Err("Не найден pipewire".into());
            }
            Ok(Box::new(FakeHelper { end: self.end.subscribe(), dropped: self.dropped.clone() }))
        }
    }

    /// The test's hold on a fake canceller: its helpers' drops, and the
    /// word that ends them.
    struct Hold {
        dropped: Arc<AtomicUsize>,
        end: watch::Sender<bool>,
    }
    impl Hold {
        fn end(&self) {
            self.end.send_replace(true);
        }
        fn dropped(&self) -> usize {
            self.dropped.load(Ordering::SeqCst)
        }
    }

    fn fake(fail: bool) -> (Arc<dyn Canceller>, Hold) {
        let (canceller, hold, _) = fake_spawning(fail);
        (canceller, hold)
    }

    /// [`fake`], and the sessions it spawned helpers for.
    fn fake_spawning(fail: bool) -> (Arc<dyn Canceller>, Hold, Arc<Mutex<Vec<u64>>>) {
        let dropped = Arc::new(AtomicUsize::new(0));
        let spawned = Arc::new(Mutex::new(Vec::new()));
        let (end, _) = watch::channel(false);
        let canceller = Arc::new(Fake { fail, end: end.clone(), dropped: dropped.clone(), spawned: spawned.clone() });
        (canceller, Hold { dropped, end }, spawned)
    }

    /// Where `run` says it: `tx`, and the session's status, returned.
    fn say(tx: mpsc::Sender<Event>) -> (Say, watch::Receiver<Option<EchoStatus>>) {
        let (status, told) = watch::channel(None);
        (Say { events: tx, status }, told)
    }

    const SHORT: Duration = Duration::from_millis(40);
    /// A guard against a hang, not a pace: what the run says comes in
    /// `SHORT` on a quiet machine.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn events(rx: &mpsc::Receiver<Event>) -> Vec<Event> {
        rx.try_iter().collect()
    }

    /// The next thing the run says.
    fn next(rx: &mpsc::Receiver<Event>) -> Event {
        rx.recv_timeout(PATIENCE).expect("the canceller's run said nothing")
    }

    /// `run` in `mode` on a runtime of its own thread, as the session's.
    fn running(canceller: Arc<dyn Canceller>, mode: Echo, speech: SpeechTarget, tx: mpsc::Sender<Event>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || runtime().block_on(run(canceller.clone(), mode, 0, canceller.route(mode, 0), speech, say(tx).0, SHORT)))
    }

    #[test]
    fn dictation_starts_no_canceller() {
        let (canceller, _) = fake(false);
        let (tx, _rx) = mpsc::channel();
        assert!(session(canceller.clone(), Echo::Off, SpeechTarget::default(), tx.clone()).is_none());
        let talk = session(canceller, Echo::Monitor, SpeechTarget::default(), tx).unwrap();
        assert_eq!(talk.capture.as_deref(), Some("aec-source"));
    }

    #[test]
    fn a_canceller_that_cannot_start_leaves_the_text_filter() {
        for fail in [true, false] {
            let (canceller, hold) = fake(fail);
            // A helper that runs ends before it settles.
            hold.end();
            let (tx, rx) = mpsc::channel();
            let speech = SpeechTarget::default();
            let (say, status) = say(tx);
            runtime().block_on(run(canceller.clone(), Echo::Sink, 0, canceller.route(Echo::Sink, 0), speech.clone(), say, SHORT));
            assert_eq!(events(&rx), [Event::Echo(EchoStatus::TextOnly)], "fail {fail}");
            assert_eq!(*status.borrow(), Some(EchoStatus::TextOnly), "the session is told too: its microphone hears the speakers");
            assert_eq!(speech.get(), None, "speech stays on the default output");
            assert_eq!(hold.dropped(), usize::from(!fail), "a helper that ran is reaped");
        }
    }

    #[test]
    fn a_running_canceller_takes_speech_until_it_stops() {
        let (canceller, hold) = fake(false);
        let (tx, rx) = mpsc::channel();
        let speech = SpeechTarget::default();
        let task = running(canceller, Echo::Sink, speech.clone(), tx);
        assert_eq!(next(&rx), Event::Echo(EchoStatus::Cancelled));
        assert_eq!(speech.get().as_deref(), Some("aec-sink"), "speech plays into the canceller's sink");
        hold.end();
        assert_eq!(next(&rx), Event::Echo(EchoStatus::TextOnly));
        task.join().unwrap();
        assert_eq!(speech.get(), None, "back to the default output once it stopped");
        assert_eq!(hold.dropped(), 1);
        assert_eq!(events(&rx), []);
    }

    #[test]
    fn monitor_mode_leaves_speech_on_the_default_output() {
        let (canceller, hold) = fake(false);
        let (tx, rx) = mpsc::channel();
        let speech = SpeechTarget::default();
        let task = running(canceller, Echo::Monitor, speech.clone(), tx);
        assert_eq!(next(&rx), Event::Echo(EchoStatus::Cancelled));
        assert_eq!(speech.get(), None);
        hold.end();
        assert_eq!(next(&rx), Event::Echo(EchoStatus::TextOnly));
        task.join().unwrap();
        assert_eq!(speech.get(), None);
    }

    #[test]
    fn the_session_ending_kills_the_helper_and_frees_speech() {
        let (canceller, hold) = fake(false);
        let (tx, rx) = mpsc::channel();
        let speech = SpeechTarget::default();
        let mut talk = session(canceller, Echo::Sink, speech.clone(), tx).unwrap();
        // The session's own loop polls the task; it is dropped once the
        // canceller runs.
        let runtime = runtime();
        let cancelled = runtime.block_on(async {
            let polled = std::future::poll_fn(|cx| {
                let _ = talk.task.as_mut().poll(cx);
                match rx.try_recv() {
                    Ok(event) => std::task::Poll::Ready(event),
                    Err(_) => std::task::Poll::Pending,
                }
            });
            // Polled again when the settle timer fires in `run`.
            tokio::time::timeout(PATIENCE, polled).await.expect("the canceller never started")
        });
        assert_eq!(cancelled, Event::Echo(EchoStatus::Cancelled));
        assert_eq!(*talk.status.borrow(), Some(EchoStatus::Cancelled), "the session knows it too");
        assert_eq!(speech.get().as_deref(), Some("aec-sink"));
        drop(talk);
        assert_eq!(hold.dropped(), 1, "the helper goes with the session");
        assert_eq!(speech.get(), None);
        // No word of it stopping: the session itself is gone.
        assert_eq!(events(&rx), []);
    }

    /// A session replacing another gets a canceller of its own: the old
    /// one, still going away, cannot take its nodes or its config.
    #[test]
    fn each_session_s_canceller_is_its_own() {
        let (canceller, _hold, spawned) = fake_spawning(true);
        let (tx, _rx) = mpsc::channel();
        let first = session(canceller.clone(), Echo::Monitor, SpeechTarget::default(), tx.clone()).unwrap();
        let second = session(canceller, Echo::Monitor, SpeechTarget::default(), tx).unwrap();
        let runtime = runtime();
        runtime.block_on(second.task);
        runtime.block_on(first.task);
        let spawned = spawned.lock().unwrap().clone();
        assert!(spawned.len() == 2 && spawned[0] != spawned[1], "{spawned:?}");
    }
}
