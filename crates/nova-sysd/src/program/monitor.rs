// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program that prints when something changes (`pw-dump --monitor`), kept
//! running for its source: when it ends (PipeWire restarted, say) it is
//! started again after a pause that grows while it keeps ending soon. Its
//! end is what wakes the thread; nothing polls. Dropping the [`Monitor`]
//! stops the program and the thread.

use super::command;
use std::{
    process::{ChildStdout, Stdio},
    sync::{mpsc, Arc, Condvar, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// The pauses before a monitor that ended is started again.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    /// The first pause.
    pub first: Duration,
    /// Doubling stops here.
    pub most: Duration,
    /// A run at least this long was no failure: the next pause is `first`.
    pub steady: Duration,
}

impl Backoff {
    pub const DEFAULT: Backoff = Backoff { first: Duration::from_secs(1), most: Duration::from_secs(30), steady: Duration::from_secs(60) };
}

/// What the owner and the thread read of each other.
#[derive(Default)]
struct State {
    /// The program running and not reaped yet: its pid cannot go to another
    /// process, so a kill through it is safe.
    pid: Option<u32>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Wakes a pause when the monitor is stopped.
    stop: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits `pause` unless stopped meanwhile; false when stopped.
    fn pause(&self, pause: Duration) -> bool {
        let state = self.lock();
        let (state, _) = self.stop.wait_timeout_while(state, pause, |s| !s.stopped).unwrap_or_else(PoisonError::into_inner);
        !state.stopped
    }
}

/// A monitor program kept running on a thread of its own.
pub struct Monitor {
    shared: Arc<Shared>,
}

impl Monitor {
    /// Starts `program` and hands its output to `watch`, which returns once
    /// the output ends: true to have the program started again, false when
    /// its source is gone. None when the program cannot start at all.
    pub fn start(program: &str, args: &[&str], backoff: Backoff, watch: impl FnMut(ChildStdout) -> bool + Send + 'static) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let (started, first) = mpsc::channel();
        let (program, args) = (program.to_owned(), args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let ours = shared.clone();
        // The program is started on this thread: its parent-death signal
        // follows the thread that started it.
        let spawned = thread::Builder::new().name(format!("watch {program}")).spawn(move || keep(&program, &args, backoff, &ours, started, watch));
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread for a monitor");
            return None;
        }
        first.recv().unwrap_or(false).then_some(Self { shared })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.stopped = true;
        if let Some(pid) = state.pid {
            // SAFETY: a plain kill of a child not reaped yet (see `State::pid`).
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        self.shared.stop.notify_all();
    }
}

/// The monitor's thread: runs the program again and again until stopped or
/// `watch` says no. `started` hears whether the first start went.
fn keep(program: &str, args: &[String], backoff: Backoff, shared: &Shared, started: mpsc::Sender<bool>, mut watch: impl FnMut(ChildStdout) -> bool) {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut first = Some(started);
    let mut pause = backoff.first;
    loop {
        match command(program, &args).stderr(Stdio::null()).spawn() {
            Err(err) => {
                if let Some(started) = first.take() {
                    tracing::debug!(%err, program, "no monitor");
                    let _ = started.send(false);
                    return;
                }
                tracing::warn!(%err, program, "cannot start the monitor again");
            }
            Ok(mut child) => {
                {
                    let mut state = shared.lock();
                    if state.stopped {
                        drop(state);
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    state.pid = Some(child.id());
                }
                if let Some(started) = first.take() {
                    let _ = started.send(true);
                }
                let since = Instant::now();
                let again = child.stdout.take().is_some_and(&mut watch);
                // Out of reach of a kill before it is reaped.
                shared.lock().pid = None;
                let _ = child.kill();
                let _ = child.wait();
                if !again {
                    return;
                }
                if since.elapsed() >= backoff.steady {
                    pause = backoff.first;
                }
                tracing::info!(program, ?pause, "the monitor ended; starting it again");
            }
        }
        if !shared.pause(pause) {
            return;
        }
        pause = (pause * 2).min(backoff.most);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    const QUICK: Backoff = Backoff { first: Duration::from_millis(10), most: Duration::from_millis(40), steady: Duration::from_secs(3600) };

    /// Waits until only the test holds `arc`: the monitor's thread is gone.
    fn thread_ends<T>(arc: &Arc<T>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Arc::strong_count(arc) > 1 {
            assert!(Instant::now() < deadline, "the monitor's thread lives on");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_monitor_that_ends_is_started_again_until_its_source_is_gone() {
        let (tx, runs) = mpsc::channel();
        let count = Arc::new(Mutex::new(0));
        let ours = count.clone();
        let monitor = Monitor::start("sh", &["-c", "echo run"], QUICK, move |mut out| {
            let mut text = String::new();
            let _ = out.read_to_string(&mut text);
            let _ = tx.send(text);
            let mut n = ours.lock().unwrap();
            *n += 1;
            *n < 4
        });
        assert!(monitor.is_some());
        let got: Vec<String> = (0..4).map(|_| runs.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert!(got.iter().all(|t| t == "run\n"), "{got:?}");
        thread_ends(&count);
        assert_eq!(*count.lock().unwrap(), 4, "no run after the source said no");
    }

    #[test]
    fn dropping_the_monitor_stops_the_program_and_the_thread() {
        let (tx, lines) = mpsc::channel();
        let alive = Arc::new(());
        let ours = alive.clone();
        let monitor = Monitor::start("sh", &["-c", "echo up; exec sleep 30"], QUICK, move |out| {
            let _keep = &ours;
            for line in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok) {
                let _ = tx.send(line);
            }
            true
        })
        .unwrap();
        assert_eq!(lines.recv_timeout(Duration::from_secs(5)).unwrap(), "up");
        drop(monitor);
        thread_ends(&alive);
    }

    #[test]
    fn dropping_the_monitor_during_a_pause_ends_the_thread_at_once() {
        let long = Backoff { first: Duration::from_secs(3600), ..QUICK };
        let (tx, ended) = mpsc::channel();
        let alive = Arc::new(());
        let ours = alive.clone();
        let monitor = Monitor::start("true", &[], long, move |_| {
            let _keep = &ours;
            let _ = tx.send(());
            true
        })
        .unwrap();
        ended.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(monitor);
        thread_ends(&alive);
    }

    #[test]
    fn a_program_that_cannot_start_is_no_monitor() {
        assert!(Monitor::start("/nonexistent/pw-dump", &[], QUICK, |_| true).is_none());
    }
}
