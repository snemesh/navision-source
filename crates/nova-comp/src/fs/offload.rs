// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Small work that may block on the file system — a look at a path an agent
//! or a script named, a program started from it — done on a short-lived
//! thread instead of the event loop's: a path on a hung network mount
//! (NFS, sshfs) then stalls that thread, never the compositor. What the
//! work answers goes back on a channel the caller holds (the control
//! socket's replies). At most [`MAX_UNDER_WAY`] run at once: past that the
//! disk does not answer, and more work is refused instead of piling up
//! threads.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, OnceLock,
};

/// Threads that may be at work (or stuck) at once.
const MAX_UNDER_WAY: usize = 16;

/// The threads under way, shared by every caller.
fn under_way() -> &'static Arc<AtomicUsize> {
    static UNDER_WAY: OnceLock<Arc<AtomicUsize>> = OnceLock::new();
    UNDER_WAY.get_or_init(Default::default)
}

/// Run `work` on a thread named `name`; an error says why it could not.
pub fn run(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    run_counted(under_way(), MAX_UNDER_WAY, name, work)
}

fn run_counted(count: &Arc<AtomicUsize>, max: usize, name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    if count.fetch_add(1, Ordering::AcqRel) >= max {
        count.fetch_sub(1, Ordering::AcqRel);
        return Err("the file system does not answer: too much is waiting for it".into());
    }
    let done = Done(count.clone());
    nova_panic::spawn(name, move || {
        let _done = done;
        work();
    })
        .map(drop)
        .map_err(|err| format!("no thread for it: {err}"))
}

/// Counts its thread off however the work ends (a panic too).
struct Done(Arc<AtomicUsize>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn stuck_work_holds_its_place_until_it_ends_and_more_is_refused() {
        let count = Arc::new(AtomicUsize::new(0));
        let (release, stuck) = mpsc::channel::<()>();
        let stuck = Arc::new(std::sync::Mutex::new(stuck));
        let (said, heard) = mpsc::channel();
        for _ in 0..2 {
            let (stuck, said) = (stuck.clone(), said.clone());
            run_counted(&count, 2, "test-stuck", move || {
                let _ = stuck.lock().unwrap().recv();
                let _ = said.send(());
            })
            .unwrap();
        }
        assert!(run_counted(&count, 2, "test-more", || {}).unwrap_err().contains("does not answer"), "a hung mount piles up no threads");
        assert_eq!(count.load(Ordering::Acquire), 2);
        release.send(()).unwrap();
        heard.recv_timeout(Duration::from_secs(5)).unwrap();
        // The place is given back once the thread is done.
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while count.load(Ordering::Acquire) > 1 && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        let (ran, runs) = mpsc::channel();
        run_counted(&count, 2, "test-again", move || ran.send(()).unwrap()).unwrap();
        runs.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(release);
    }
}
