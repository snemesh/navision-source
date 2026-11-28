// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame's wait for its GPU and its CPU copy, made by a worker thread
//! of its monitor instead of on the event loop: a slow or hung GPU then
//! holds only its own monitor's frame, not input, the clients and the
//! other monitors (`scripts/check-gpu-wait`). The drawn frame waits
//! parked until the worker answers ([`crate::backend::udev::draw`]).
//!
//! Each monitor has a worker of its own, started with its first job and
//! gone with the monitor: two monitors' waits never queue behind each
//! other. A worker blocks on its queue while there is no job: nothing
//! wakes. The wait is as long as the GPU takes: a frame is never cut short
//! by a number, and a monitor whose GPU hangs keeps its last frame (and
//! the log says so: [`crate::backend::udev::draw`]'s watch) while the
//! rest of the session goes on.

use super::{Needs, Unready};
use crate::backend::udev::copy::{CopyJob, Fb, Shadows};
use smithay::{
    backend::{
        allocator::gbm::GbmBuffer,
        drm::{compositor::PrimarySwapchainElement, DrmNode},
        renderer::sync::SyncPoint,
    },
    reexports::{calloop::channel, drm::control::crtc},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// What a drawn frame still needs, owned, for any thread to do.
#[derive(Debug)]
pub(in crate::backend::udev) struct Job {
    sync: SyncPoint,
    /// A check made the GPU slow ([`crate::backend::udev::slow_gpu`]).
    slow: Option<Duration>,
    copy: Option<CopyJob>,
}

/// A worker's answer: which monitor's frame, and whether it may be shown.
#[derive(Debug)]
pub(in crate::backend::udev) struct Done {
    pub node: DrmNode,
    pub crtc: crtc::Handle,
    /// The parked frame it is for ([`crate::backend::udev::draw`]).
    pub id: u64,
    pub copy: Option<CopyJob>,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub(in crate::backend::udev) enum Outcome {
    /// Drawn, and copied when it had to be (what the copy took).
    Ready(Option<Duration>),
    Unready(Unready),
    /// The kernel would not map the buffers for a copy off the loop: the
    /// device's copies go back on the loop ([`Shadows::refuse_offload`]).
    CopyRefused(String),
}

impl Job {
    /// The job of a frame that `needs` something. `None`: its copy cannot
    /// be made off the loop, and the frame is made ready on it, as before.
    pub fn of(needs: Needs, frame: &PrimarySwapchainElement<GbmBuffer, Fb>, shadows: Option<&Shadows>, slow: Option<Duration>) -> Option<Self> {
        let copy = match (needs.copy, shadows) {
            (false, _) => None,
            (true, Some(shadows)) => Some(shadows.job(frame)?),
            (true, None) => return None,
        };
        Some(Self { sync: frame.sync.clone(), slow, copy })
    }

    /// Waits for the GPU, then copies: on a worker, or on the loop when
    /// no worker can take it. Gives the copy back for the loop to record.
    pub fn run(self) -> (Option<CopyJob>, Outcome) {
        let at = Instant::now();
        if let Some(slow) = self.slow {
            std::thread::sleep(slow);
        }
        if let Err(err) = self.sync.wait() {
            return (self.copy, Outcome::Unready(Unready::Wait(format!("{err:?}"))));
        }
        tracing::debug!(took_ms = at.elapsed().as_secs_f64() * 1000.0, "gpu wait");
        let outcome = match &self.copy {
            None => Outcome::Ready(None),
            Some(job) => match job.copy.run() {
                Ok(took) => Outcome::Ready(Some(took)),
                Err(err) => Outcome::CopyRefused(err.to_string()),
            },
        };
        (self.copy, outcome)
    }
}

/// A monitor's worker: its queue of jobs, once it was started.
#[derive(Debug, Default)]
pub(in crate::backend::udev) struct Worker {
    jobs: Option<mpsc::Sender<(u64, Job)>>,
}

impl Worker {
    /// Hands `job` (frame `id` of `node`'s `crtc`) to the worker, started
    /// with its first job; its answer comes through `done`. The job back
    /// when no worker takes it (the thread could not start, or panicked
    /// out of its loop): the caller makes it on the loop then.
    pub fn send(&mut self, (node, crtc): (DrmNode, crtc::Handle), id: u64, job: Job, done: &channel::Sender<Done>) -> Result<(), Box<Job>> {
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::channel::<(u64, Job)>();
            let done = done.clone();
            let started = nova_panic::spawn("nova-gpu-wait", move || {
                while let Ok((id, job)) = rx.recv() {
                    // A job that panics is that frame's failure, not the worker's end.
                    let (copy, outcome) = nova_panic::catch(|| job.run()).unwrap_or((None, Outcome::Unready(Unready::Wait("the worker panicked".into()))));
                    if done.send(Done { node, crtc, id, copy, outcome }).is_err() {
                        return; // the loop is gone
                    }
                }
            });
            match started {
                Ok(_) => self.jobs = Some(tx),
                Err(err) => {
                    tracing::warn!(%err, "gpu wait: no worker thread; frames are made ready on the event loop");
                    return Err(Box::new(job));
                }
            }
        }
        let jobs = self.jobs.as_ref().expect("started above");
        jobs.send((id, job)).map_err(|mpsc::SendError((_, job))| {
            self.jobs = None;
            Box::new(job)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_drawn_already_is_ready_at_once() {
        let job = Job { sync: SyncPoint::signaled(), slow: None, copy: None };
        assert!(matches!(job.run(), (None, Outcome::Ready(None))));
    }

    #[test]
    fn a_slow_gpu_is_waited_for_as_long_as_it_takes() {
        let job = Job { sync: SyncPoint::signaled(), slow: Some(Duration::from_millis(20)), copy: None };
        let at = Instant::now();
        assert!(matches!(job.run().1, Outcome::Ready(None)));
        assert!(at.elapsed() >= Duration::from_millis(20));
    }
}
