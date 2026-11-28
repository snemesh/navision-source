// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Lowering the other programs' sound while NovaOS speaks (Settings →
//! Голос, «Приглушать остальной звук»). The speech queue holds an
//! [`OnAir`] guard for as long as a piece is heard; a [`Ducking`] lowers
//! every other playback stream to the speech's [`Duck`] share of its own
//! volume when the first guard appears, and gives them back with a short
//! fade a moment after the last one is gone (pieces that follow each other
//! do not pump the music). What is lowered and how is [`lowered`]; the
//! streams themselves are reached through a [`Mixer`], PipeWire's on this
//! machine ([`pipewire`]).
//!
//! The work runs on a thread of its own ([`work`]), started with the first
//! speech that lowers anything and ended once everything is given back:
//! the speech runtime never waits for the mixer, and a quiet service runs
//! nothing. Every service of the session (the compositor's, the Помощник
//! window's) shares one record of what is lowered and who asks for it
//! ([`ledger`]): a service gives back only what no live service still
//! wants lowered, and what a dead one left is given back by its
//! [`keeper`] the moment it dies, or by the next service as it starts. A
//! mixer that fails while giving back is asked again a few times
//! ([`Timing::retry`]); what is still lowered after that stays recorded for
//! the next speech or start.

pub mod keeper;
pub mod ledger;
pub mod lowered;
pub mod pipewire;
mod work;

use ledger::Book;
use lowered::Stream;
use nova_voice::Duck;
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use work::{Back, Watch, Work};

/// Tells whoever cares that speech is heard.
pub trait OnAir: Send + Sync {
    /// Speech is heard from now until the guard returned is dropped.
    fn on(&self, duck: Duck) -> Box<dyn Send>;
    /// The service is ending: whatever is lowered comes back now, before
    /// the process exits (the guards may still be held by the speech task).
    fn end(&self) {}
}

/// Nothing is lowered (the fake service, a transport with no mixer).
pub struct Nothing;

impl OnAir for Nothing {
    fn on(&self, _: Duck) -> Box<dyn Send> {
        Box::new(())
    }
}

/// The playback streams of other programs and their volumes.
pub trait Mixer: Send {
    /// Every playback stream but NovaOS's own speech.
    fn streams(&mut self) -> Result<Vec<Stream>, String>;
    /// Sets each stream `id` to its channels' volumes.
    fn set(&mut self, changes: &[(u32, Vec<f32>)]) -> Result<(), String>;
    /// Whether the session manager takes a stream's volume for its
    /// program's own: off while others are lowered (a lowered volume is
    /// NovaOS's, not the program's), on again once all is given back.
    /// Turns on only what it turned off.
    fn remember(&mut self, on: bool) -> Result<(), String>;
}

/// How ducking moves.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// How long after the last speech the others come back.
    pub hold: Duration,
    /// Steps down and up, and the time between two.
    pub down: usize,
    pub up: usize,
    pub step: Duration,
    /// After a mixer that failed to give back, the next try, and how many.
    pub retry: Duration,
    pub tries: usize,
}

impl Timing {
    /// Down in ~120 ms, up in ~400 ms after 0.8 s of quiet. A failed give
    /// back is tried each second for 15 s: `pw-dump` and `pw-cli` fail while
    /// PipeWire restarts (a second or two) or is overloaded; one that is not
    /// back after 15 s is not coming back soon, and the file keeps what is
    /// lowered for the next speech or the next start of the service, so
    /// nothing is forgotten and nothing tries forever.
    pub const LIVE: Timing =
        Timing { hold: Duration::from_millis(800), down: 3, up: 10, step: Duration::from_millis(40), retry: Duration::from_secs(1), tries: 15 };
}

pub enum Order {
    On(f32),
    Off,
}

struct Slot {
    orders: Option<mpsc::Sender<Order>>,
    /// Guards alive.
    heard: usize,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Shared {
    mixer: Box<dyn Fn() -> Box<dyn Mixer> + Send + Sync>,
    /// The session's record of what is lowered; none: this service's memory.
    book: Option<Book>,
    timing: Timing,
    /// Started when this service first holds anything lowered.
    watch: Option<Watch>,
    slot: Mutex<Slot>,
}

/// Lowers the others through a [`Mixer`] made when needed.
pub struct Ducking(Arc<Shared>);

impl Ducking {
    /// What a dead service left lowered in `file`'s record (killed or
    /// crashed, with no keeper) is given back now — but nothing a live
    /// one still holds lowered; without a record nothing starts.
    #[cfg(test)]
    pub fn new(mixer: impl Fn() -> Box<dyn Mixer> + Send + Sync + 'static, file: Option<PathBuf>, timing: Timing) -> Self {
        Self::watched(mixer, file, timing, None)
    }

    fn watched(mixer: impl Fn() -> Box<dyn Mixer> + Send + Sync + 'static, file: Option<PathBuf>, timing: Timing, watch: Option<Watch>) -> Self {
        let slot = Mutex::new(Slot { orders: None, heard: 0, thread: None });
        let shared = Arc::new(Shared { mixer: Box::new(mixer), book: file.map(Book::new), timing, watch, slot });
        if left(&shared) {
            let mut slot = shared.slot.lock().unwrap_or_else(|e| e.into_inner());
            if wake(&shared, &mut slot) {
                if let Some(orders) = &slot.orders {
                    let _ = orders.send(Order::Off);
                }
            }
        }
        Self(shared)
    }

    /// PipeWire's streams, recorded in `$XDG_RUNTIME_DIR` while lowered,
    /// with a keeper process for each service that lowers.
    pub fn live() -> Self {
        // A unit test that got here would give back or lower the user's own
        // streams through their session's record (#1587): tests use a Mixer
        // of their own and a record in a folder of their own.
        if cfg!(test) {
            panic!("unit tests never duck the user's own streams");
        }
        let (file, mark) = live_paths();
        let watch = file.is_some().then(keeper::spawn);
        Self::watched(move || Box::new(pipewire::PipeWire::new(mark.clone())), file, Timing::LIVE, watch)
    }
}

/// The record and the mark of WirePlumber's memory in `$XDG_RUNTIME_DIR`.
fn live_paths() -> (Option<PathBuf>, Option<PathBuf>) {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    (dir.as_ref().map(|d| d.join("nova-voxd-duck.json")), dir.map(|d| d.join("nova-voxd-duck-memory-off")))
}

/// `nova-voxd --duck-keeper ID`: the keeper of the live service holder `ID`.
pub fn keeper_main(id: &str) {
    let (Some(file), mark) = live_paths() else { return };
    keeper::keep(Book::new(file), id, Box::new(pipewire::PipeWire::new(mark)), Timing::LIVE);
}

impl Drop for Ducking {
    fn drop(&mut self) {
        self.end();
    }
}

/// Something is recorded: lowered streams, or a holder that may be dead.
fn left(shared: &Shared) -> bool {
    shared.book.as_ref().is_some_and(Book::any)
}

/// Starts the ducking thread unless it runs; false when there is none.
fn wake(shared: &Arc<Shared>, slot: &mut Slot) -> bool {
    if slot.orders.is_some() {
        return true;
    }
    let (orders, inbox) = mpsc::channel();
    if let Some(old) = slot.thread.take() {
        // It has given everything back and is on its way out.
        let _ = old.join();
    }
    let s = shared.clone();
    match std::thread::Builder::new().name("duck".into()).spawn(move || run(s, inbox)) {
        Ok(thread) => {
            slot.thread = Some(thread);
            slot.orders = Some(orders);
            true
        }
        // Others stay as loud as they are.
        Err(err) => {
            tracing::warn!(%err, "vox: no thread to make others quieter");
            false
        }
    }
}

struct Guard(Arc<Shared>);

impl Drop for Guard {
    fn drop(&mut self) {
        let mut slot = self.0.slot.lock().unwrap_or_else(|e| e.into_inner());
        slot.heard = slot.heard.saturating_sub(1);
        if slot.heard == 0 {
            if let Some(orders) = &slot.orders {
                let _ = orders.send(Order::Off);
            }
        }
    }
}

impl OnAir for Ducking {
    fn on(&self, duck: Duck) -> Box<dyn Send> {
        let shared = &self.0;
        let mut slot = shared.slot.lock().unwrap_or_else(|e| e.into_inner());
        slot.heard += 1;
        let level = duck.level();
        if slot.orders.is_none() && (level < 1.0 || left(shared)) {
            wake(shared, &mut slot);
        }
        if let Some(orders) = &slot.orders {
            let _ = orders.send(Order::On(level));
        }
        Box::new(Guard(shared.clone()))
    }

    fn end(&self) {
        let thread = {
            let mut slot = self.0.slot.lock().unwrap_or_else(|e| e.into_inner());
            slot.orders = None;
            slot.thread.take()
        };
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

/// The ducking thread: lowers on speech, gives back after the hold, ends
/// when this service holds nothing lowered any more.
fn run(shared: Arc<Shared>, inbox: mpsc::Receiver<Order>) {
    let mut work = Work::new((shared.mixer)(), shared.book.clone(), shared.timing, ledger::fresh_id(), shared.watch.clone());
    let mut back_at: Option<Instant> = None;
    let mut next: Option<Order> = None;
    // Failed give backs in a row.
    let mut failed = 0;
    loop {
        let order = match next.take() {
            Some(o) => Ok(o),
            None => match back_at {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            },
        };
        match order {
            Ok(Order::On(level)) => {
                back_at = None;
                failed = 0;
                work.level = (level < 1.0).then_some(level);
                // A mixer that fails here lowers nothing; the next piece tries again.
                let _ = work.converge(shared.timing.down, None);
            }
            Ok(Order::Off) => back_at = Some(Instant::now() + shared.timing.hold),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                back_at = None;
                work.level = None;
                let mut done = true;
                match work.converge(shared.timing.up, Some(&inbox)) {
                    Back::Done => failed = 0,
                    Back::Cut(order) => next = Some(order),
                    Back::Ended => break,
                    Back::Failed => {
                        failed += 1;
                        if failed < shared.timing.tries {
                            back_at = Some(Instant::now() + shared.timing.retry);
                            done = false;
                        } else {
                            tracing::warn!(tries = failed, "duck: cannot give the others their volume back; the next speech or start tries again");
                        }
                    }
                }
                if done && next.is_none() {
                    let mut slot = shared.slot.lock().unwrap_or_else(|e| e.into_inner());
                    match inbox.try_recv() {
                        Ok(o) => next = Some(o),
                        Err(_) => {
                            slot.orders = None;
                            break;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                work.level = None;
                let _ = work.converge(1, None);
                break;
            }
        }
    }
    work.finish();
}

#[cfg(test)]
mod tests {
    use super::lowered::Lowered;
    use super::*;

    /// Streams in memory; every change is logged.
    #[derive(Clone, Default)]
    struct Desk {
        streams: Arc<Mutex<Vec<Stream>>>,
        sets: Arc<Mutex<Vec<(u32, f32)>>>,
        made: Arc<Mutex<usize>>,
        /// The session manager's volume memory: on unless turned off.
        forgets: Arc<Mutex<bool>>,
        /// The next this many lists fail, as `pw-dump` does while PipeWire restarts.
        fails: Arc<Mutex<usize>>,
        /// The set that kills: it lands, then the ducking thread dies as a
        /// SIGKILLed service would, with nothing given back or saved after.
        dies_at: Arc<Mutex<Option<usize>>>,
    }

    impl Mixer for Desk {
        fn streams(&mut self) -> Result<Vec<Stream>, String> {
            let mut fails = self.fails.lock().unwrap();
            if *fails > 0 {
                *fails -= 1;
                return Err("pw-dump: no PipeWire".into());
            }
            Ok(self.streams.lock().unwrap().clone())
        }
        fn set(&mut self, changes: &[(u32, Vec<f32>)]) -> Result<(), String> {
            {
                let mut streams = self.streams.lock().unwrap();
                for (id, v) in changes {
                    self.sets.lock().unwrap().push((*id, v[0]));
                    if let Some(s) = streams.iter_mut().find(|s| s.id == *id) {
                        s.volumes = v.clone();
                    }
                }
            }
            let mut dies = self.dies_at.lock().unwrap();
            if let Some(n) = dies.as_mut() {
                *n -= 1;
                if *n == 0 {
                    *dies = None;
                    drop(dies);
                    panic!("killed in the middle of a fade (the test's SIGKILL)");
                }
            }
            Ok(())
        }
        fn remember(&mut self, on: bool) -> Result<(), String> {
            *self.forgets.lock().unwrap() = !on;
            Ok(())
        }
    }

    const FAST: Timing =
        Timing { hold: Duration::from_millis(80), down: 2, up: 3, step: Duration::from_millis(1), retry: Duration::from_millis(20), tries: 3 };

    fn ducking(desk: &Desk, file: Option<PathBuf>) -> Ducking {
        let d = desk.clone();
        Ducking::new(
            move || {
                *d.made.lock().unwrap() += 1;
                Box::new(d.clone())
            },
            file,
            FAST,
        )
    }

    fn volume(desk: &Desk, id: u32) -> f32 {
        desk.streams.lock().unwrap().iter().find(|s| s.id == id).unwrap().volumes[0]
    }

    fn wait_for(what: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(3);
        while !what() {
            assert!(Instant::now() < until, "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn quiet(d: &Ducking) -> bool {
        d.0.slot.lock().unwrap().orders.is_none()
    }

    #[test]
    fn music_goes_down_while_speech_is_heard_and_comes_back_after_it() {
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8, 0.8], app: String::new() });
        let d = ducking(&desk, None);
        let first = d.on(Duck::Strong);
        wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
        // The next piece starts before the hold is over: no pumping.
        drop(first);
        let second = d.on(Duck::Strong);
        std::thread::sleep(FAST.hold * 2);
        assert!((volume(&desk, 40) - 0.16).abs() < 1e-4, "still down while speech goes on");
        assert!(*desk.forgets.lock().unwrap(), "a lowered volume is not remembered as the program's");
        drop(second);
        wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        wait_for(|| quiet(&d));
        assert!(!*desk.forgets.lock().unwrap(), "remembered again once given back");
        let sets = desk.sets.lock().unwrap().clone();
        assert!(sets.len() >= FAST.down + FAST.up, "it fades: {sets:?}");
    }

    #[test]
    fn off_lowers_nothing_and_starts_no_thread() {
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8, 0.8], app: String::new() });
        let d = ducking(&desk, None);
        drop(d.on(Duck::Off));
        assert!(quiet(&d) && *desk.made.lock().unwrap() == 0 && !*desk.forgets.lock().unwrap());
        assert!(desk.sets.lock().unwrap().is_empty());
    }

    #[test]
    fn the_end_of_the_service_gives_everything_back_at_once() {
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![1.0], app: String::new() });
        let d = ducking(&desk, None);
        let guard = d.on(Duck::Light);
        wait_for(|| (volume(&desk, 40) - 0.5).abs() < 1e-4);
        assert!(*desk.forgets.lock().unwrap());
        drop(d);
        assert_eq!(volume(&desk, 40), 1.0);
        assert!(!*desk.forgets.lock().unwrap(), "the memory is on again as the service ends");
        drop(guard);
    }

    #[test]
    fn a_crashed_service_gives_back_what_it_lowered_the_next_time() {
        let file = std::env::temp_dir().join(format!("nova-voxd-duck-test-{}.json", std::process::id()));
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 9, id: 40, volumes: vec![1.0], app: String::new() });
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.2, &desk.streams.lock().unwrap());
        lowered.played(9, &moves[0].to);
        std::fs::write(&file, serde_json::to_vec(&lowered).unwrap()).unwrap();
        desk.streams.lock().unwrap()[0].volumes = vec![0.2];
        // The next speech with «Нет» still gives it back, and the file goes.
        let d = ducking(&desk, Some(file.clone()));
        drop(d.on(Duck::Off));
        wait_for(|| (volume(&desk, 40) - 1.0).abs() < 1e-4);
        wait_for(|| !file.exists());
    }

    /// A file left lowered by a killed service, the stream at its lowered volume.
    fn left_lowered(desk: &Desk, name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("nova-voxd-duck-{name}-{}.json", std::process::id()));
        desk.streams.lock().unwrap().push(Stream { serial: 9, id: 40, volumes: vec![1.0], app: String::new() });
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.2, &desk.streams.lock().unwrap());
        lowered.played(9, &moves[0].to);
        std::fs::write(&file, serde_json::to_vec(&lowered).unwrap()).unwrap();
        desk.streams.lock().unwrap()[0].volumes = vec![0.2];
        file
    }

    #[test]
    fn a_killed_service_gives_back_what_it_lowered_as_the_next_one_starts() {
        let desk = Desk::default();
        let file = left_lowered(&desk, "start");
        // No speech at all: starting is enough.
        let d = ducking(&desk, Some(file.clone()));
        wait_for(|| (volume(&desk, 40) - 1.0).abs() < 1e-4);
        wait_for(|| !file.exists() && quiet(&d));
        // Without a file nothing is started.
        let other = Desk::default();
        let d = ducking(&other, Some(file.clone()));
        assert!(quiet(&d) && *other.made.lock().unwrap() == 0);
    }

    #[test]
    fn a_mixer_that_fails_while_giving_back_is_asked_again() {
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8], app: String::new() });
        let d = ducking(&desk, None);
        let guard = d.on(Duck::Strong);
        wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
        *desk.fails.lock().unwrap() = 1;
        drop(guard);
        wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        wait_for(|| quiet(&d));
        assert!(!*desk.forgets.lock().unwrap());
    }

    #[test]
    fn what_a_mixer_never_takes_back_stays_in_the_file() {
        let desk = Desk::default();
        let file = left_lowered(&desk, "never");
        *desk.fails.lock().unwrap() = usize::MAX;
        let d = ducking(&desk, Some(file.clone()));
        wait_for(|| quiet(&d));
        assert!(file.exists(), "kept for the next speech or start");
        assert_eq!(volume(&desk, 40), 0.2);
        // PipeWire is back: the next speech gives it back.
        *desk.fails.lock().unwrap() = 0;
        drop(d.on(Duck::Off));
        wait_for(|| (volume(&desk, 40) - 1.0).abs() < 1e-4);
        wait_for(|| !file.exists());
    }

    fn shared_file(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("nova-voxd-duck-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        file
    }

    #[test]
    fn a_second_service_starting_gives_back_nothing_while_the_first_one_speaks() {
        let file = shared_file("two");
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8], app: String::new() });
        let first = ducking(&desk, Some(file.clone()));
        let speech = first.on(Duck::Strong);
        wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
        // Dictation starts the compositor's service while the Помощник speaks.
        let second = ducking(&desk, Some(file.clone()));
        // Its start looked at the record and found a live holder.
        wait_for(|| quiet(&second));
        assert!((volume(&desk, 40) - 0.16).abs() < 1e-4, "still lowered under the first one's speech: {}", volume(&desk, 40));
        assert!(*desk.forgets.lock().unwrap(), "the memory stays off while it speaks");
        drop(speech);
        wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        wait_for(|| quiet(&first) && quiet(&second) && !file.exists());
        assert!(!*desk.forgets.lock().unwrap());
    }

    #[test]
    fn two_services_lowering_at_once_share_the_original_volume() {
        let file = shared_file("both");
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8], app: String::new() });
        let a = ducking(&desk, Some(file.clone()));
        let b = ducking(&desk, Some(file.clone()));
        let one = a.on(Duck::Strong);
        wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
        let two = b.on(Duck::Strong);
        // The first is done; the second still speaks: the music stays down.
        drop(one);
        // Its give back looked at the record and found the second speaking.
        wait_for(|| quiet(&a));
        assert!((volume(&desk, 40) - 0.16).abs() < 1e-4, "still lowered under the second one's speech: {}", volume(&desk, 40));
        drop(two);
        wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        wait_for(|| quiet(&a) && quiet(&b) && !file.exists());
        // Again and again: never lower than a share of the original.
        for _ in 0..3 {
            let (x, y) = (a.on(Duck::Strong), b.on(Duck::Strong));
            wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
            drop((x, y));
            wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        }
        wait_for(|| quiet(&a) && quiet(&b));
        let sets = desk.sets.lock().unwrap().clone();
        assert!(sets.iter().all(|(_, v)| *v >= 0.16 - 1e-4), "never 0.2 of 0.2 (#1353): {sets:?}");
    }

    #[test]
    fn a_service_killed_in_the_middle_of_a_fade_is_given_back_to_the_original_by_the_next() {
        let file = shared_file("fade");
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8], app: String::new() });
        // Killed right after the first of the steps down landed.
        *desk.dies_at.lock().unwrap() = Some(1);
        let killed = ducking(&desk, Some(file.clone()));
        let speech = killed.on(Duck::Strong);
        wait_for(|| desk.dies_at.lock().unwrap().is_none());
        wait_for(|| killed.0.slot.lock().unwrap().thread.as_ref().is_some_and(|t| t.is_finished()));
        let between = volume(&desk, 40);
        assert!(between < 0.8 && between > 0.16, "stopped part way: {between}");
        std::mem::forget(speech);
        std::mem::forget(killed);
        let next = ducking(&desk, Some(file.clone()));
        wait_for(|| quiet(&next));
        assert!((volume(&desk, 40) - 0.8).abs() < 1e-4, "the original, not where the fade stopped: {}", volume(&desk, 40));
        assert!(!file.exists());
    }

    #[test]
    fn the_keeper_gives_back_the_moment_its_service_dies() {
        let file = shared_file("keeper");
        let desk = Desk::default();
        desk.streams.lock().unwrap().push(Stream { serial: 1, id: 40, volumes: vec![0.8], app: String::new() });
        let keepers = Arc::new(Mutex::new(Vec::new()));
        let (d, k) = (desk.clone(), keepers.clone());
        let watch: Watch = Arc::new(move |book: &Book, id: &str| {
            let (book, id, mixer) = (book.clone(), id.to_string(), Box::new(d.clone()));
            k.lock().unwrap().push(std::thread::spawn(move || keeper::keep(book, &id, mixer, FAST)));
        });
        let d = desk.clone();
        let speaking = Ducking::watched(move || Box::new(d.clone()), Some(file.clone()), FAST, Some(watch.clone()));
        let speech = speaking.on(Duck::Strong);
        wait_for(|| (volume(&desk, 40) - 0.16).abs() < 1e-4);
        // Killed after it is down, as it speaks: nothing starts after it, the keeper gives back.
        *desk.dies_at.lock().unwrap() = Some(1);
        drop(speech);
        wait_for(|| desk.dies_at.lock().unwrap().is_none());
        wait_for(|| (volume(&desk, 40) - 0.8).abs() < 1e-4);
        wait_for(|| !file.exists());
        assert!(!*desk.forgets.lock().unwrap(), "the memory is on again");
        std::mem::forget(speaking);
        for k in keepers.lock().unwrap().drain(..) {
            k.join().unwrap();
        }
        // A service that ends as it should leaves its keeper nothing to do.
        let ended = Ducking::watched(move || Box::new(desk.clone()), Some(file.clone()), FAST, Some(watch));
        drop(ended.on(Duck::Strong));
        drop(ended);
        for k in keepers.lock().unwrap().drain(..) {
            k.join().unwrap();
        }
        assert!(!file.exists());
    }
}
