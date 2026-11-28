// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keeper of a service's ducking: a small process (`nova-voxd
//! --duck-keeper ID`) started when the service first lowers anything, that
//! waits on the service's holder lock ([`super::ledger`]) — it sleeps in
//! `flock`, nothing wakes it — and gives the others back the moment the
//! service is gone without doing it itself: killed (its clients stop it
//! with SIGKILL, and it dies with them), crashed or stuck in its exit. A
//! service that ends as it should removes its holder file first, and the
//! keeper finds nothing to do. It is its own process group, so the signal
//! that kills the service does not reach it; what kills both at once (the
//! session ending) leaves the record for the next service's start.

use super::{
    ledger::{flock, Book},
    work::{Back, Watch, Work},
    Mixer, Timing,
};
use std::{fs::File, os::unix::process::CommandExt, process::Stdio, sync::Arc};

/// Waits until holder `id`'s service is gone; if it left its holder file,
/// gives back what it lowered (to what the live services still ask for).
pub fn keep(book: Book, id: &str, mixer: Box<dyn Mixer>, timing: Timing) {
    let Ok(file) = File::open(book.held_path(id)) else { return };
    if let Err(err) = flock(&file, libc::LOCK_EX) {
        tracing::warn!(%err, "duck keeper: cannot wait for the service");
        return;
    }
    {
        let Ok(open) = book.open() else { return };
        if !open.holds(id) {
            return;
        }
        tracing::info!(holder = id, "duck keeper: the service died with the others lowered; giving them back");
        open.release(id);
    }
    drop(file);
    let mut work = Work::new(mixer, Some(book), timing, id.to_string(), None);
    for _ in 0..timing.tries.max(1) {
        match work.converge(timing.up, None) {
            Back::Failed => std::thread::sleep(timing.retry),
            _ => return,
        }
    }
    tracing::warn!(tries = timing.tries, "duck keeper: cannot give the others their volume back; the next start tries again");
}

/// Starts this program again as the keeper of holder `id`, collected by a
/// thread of this process when it ends (it ends with the holder's part).
pub fn spawn() -> Watch {
    Arc::new(|_book: &Book, id: &str| {
        // `/proc/self/exe`: the very program running, even if an update replaced the file.
        let mut command = std::process::Command::new("/proc/self/exe");
        command.args(["--duck-keeper", id]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit()).process_group(0);
        match command.spawn() {
            Ok(mut child) => {
                let reaper = std::thread::Builder::new().name("duck-keeper".into()).spawn(move || {
                    let _ = child.wait();
                });
                if let Err(err) = reaper {
                    tracing::warn!(%err, "duck: cannot collect the keeper");
                }
            }
            Err(err) => tracing::warn!(%err, "duck: no keeper; a kill of this service is given back at the next start only"),
        }
    })
}
