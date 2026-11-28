// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «The microphone has sounded»: a conversation follows the speakers (its
//! echo canceller's reference, [`crate::far`]) only once its microphone
//! gives real audio.
//!
//! Why the order matters (#1451): a Bluetooth headset records and plays
//! through one SCO channel, opened when its headset profile starts. In
//! PipeWire 1.6.2 the side that starts first opens it; when the output
//! starts first (something follows the speakers' monitor), it is the
//! graph's driver, is made a follower a moment later, and from then on
//! writes nothing: the headset gets only the silence PipeWire sends to
//! keep the channel alive (`sco-io.c`), while its microphone works. When
//! the microphone opens the channel, the output joins as a follower and
//! plays. A conversation starts its recording, its canceller and its
//! speakers' recording at once, so which came first was a race: on
//! 14.11.2026 three conversations of four started after a pause were
//! silent in AirPods, and four of four were heard with the microphone
//! started first.
//!
//! So a conversation with a canceller first records the plain default
//! microphone by itself (the primer, [`prime`]) — its own microphone
//! records the canceller's source, which does not exist yet — and starts
//! the canceller and the speakers' recording once the primer sounded; the
//! primer goes when the canceller said how it runs ([`primed`]): its
//! capture holds the microphone from then on.
//!
//! The first byte that is not zero says the microphone runs: a stream
//! linked before its device runs is fed zeros by the graph, a live
//! microphone never gives exact zeros for long.
//!
//! Not covered: speech already playing to the headset while its profile
//! switches opens the channel from the output's side just the same (#1451).

use crate::mic::Mic;
use nova_voice::EchoStatus;
use std::{future::Future, pin::Pin};
use tokio::{io::AsyncReadExt, process::Command};
use std::time::Duration;
use tokio::sync::watch;

/// How long the speakers' followers wait for the microphone. A headset
/// switches to its headset profile and opens its channel in about a
/// second (AirPods Pro, 14.11: 1.14 s each of four times); a microphone
/// muted in hardware gives only zeros and must not leave the conversation
/// without its canceller, so after this the speakers are followed anyway
/// (said in the journal).
pub const FIRST_SOUND: Duration = Duration::from_secs(3);

/// The microphone's side: notes what it reads.
#[derive(Clone)]
pub struct Sounding(watch::Sender<bool>);

/// The followers' side: waits for the first sound.
#[derive(Clone)]
pub struct Sounded(watch::Receiver<bool>);

pub fn channel() -> (Sounding, Sounded) {
    let (tx, rx) = watch::channel(false);
    (Sounding(tx), Sounded(rx))
}

impl Sounding {
    /// `pcm` (s16le, a read may split a sample: any byte that is not zero is a sound) was read from the microphone.
    pub fn note(&self, pcm: &[u8]) {
        if !*self.0.borrow() && pcm.iter().any(|&byte| byte != 0) {
            self.sounded();
        }
    }

    /// Nothing is waited for (any more).
    pub fn sounded(&self) {
        self.0.send_replace(true);
    }
}

impl Sounded {
    /// Resolves once the microphone sounded, it is gone (the session
    /// ends: nothing to wait for), or after `cap`.
    pub async fn wait(mut self, cap: Duration) {
        // The primer ends the wait itself at its cap; this one only guards a primer that is stuck.
        let _ = tokio::time::timeout(cap, self.0.wait_for(|sounded| *sounded)).await;
    }
}

/// Records `microphone` (the plain default one) until it sounds, ends, or
/// `cap` is over; then nothing waits any more. The recording is returned
/// running (`None`: it would not start, or ended): it holds the
/// microphone until dropped.
pub async fn prime(microphone: Command, sounding: Sounding, cap: Duration) -> Option<Mic> {
    let mut mic = match Mic::start(microphone) {
        Ok(mic) => mic,
        Err(error) => {
            tracing::warn!(%error, "vox: the microphone's primer did not start: the speakers are followed at once");
            sounding.sounded();
            return None;
        }
    };
    let mut buffer = [0u8; 3200];
    let started = tokio::time::Instant::now();
    let heard = async {
        loop {
            match mic.audio.read(&mut buffer).await {
                Ok(n) if n > 0 => {
                    sounding.note(&buffer[..n]);
                    if *sounding.0.borrow() {
                        return true;
                    }
                }
                _ => return false,
            }
        }
    };
    let alive = match tokio::time::timeout(cap, heard).await {
        Ok(true) => {
            tracing::info!(after_ms = started.elapsed().as_millis() as u64, "vox: the microphone sounded: the speakers are followed now");
            true
        }
        Ok(false) => {
            tracing::warn!("vox: the microphone's primer ended: the speakers are followed at once");
            false
        }
        Err(_) => {
            tracing::warn!(waited_ms = cap.as_millis() as u64, "vox: the microphone gave no sound yet: the speakers are followed anyway");
            true
        }
    };
    sounding.sounded();
    alive.then_some(mic)
}

/// A canceller's `task` behind its `primer`: started once the primer is
/// through, the primer's recording let go when the canceller told how it
/// runs (`status`; its own capture holds the microphone then).
pub fn primed(
    primer: impl Future<Output = Option<Mic>> + Send + 'static,
    mut status: watch::Receiver<Option<EchoStatus>>,
    mut task: Pin<Box<dyn Future<Output = ()> + Send>>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        let primer = primer.await;
        tokio::select! {
            () = &mut task => return,
            _ = status.wait_for(|told| told.is_some()) => {}
        }
        drop(primer);
        task.await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn zeros_are_no_sound_and_a_sample_is() {
        let (sounding, sounded) = channel();
        let mut waiting = Box::pin(sounded.clone().wait(FIRST_SOUND));
        sounding.note(&[0; 3200]);
        assert!(futures_poll(&mut waiting).is_pending(), "zeros: the device does not run yet");
        sounding.note(&[0, 0, 1, 0]);
        assert!(futures_poll(&mut waiting).is_ready());
        // Later followers do not wait.
        assert!(futures_poll(&mut Box::pin(sounded.wait(FIRST_SOUND))).is_ready());
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_microphone_lets_them_go_after_the_cap() {
        let (_sounding, sounded) = channel();
        let started = tokio::time::Instant::now();
        sounded.wait(FIRST_SOUND).await;
        assert_eq!(started.elapsed(), FIRST_SOUND);
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_that_ends_first_lets_them_go_at_once() {
        let (sounding, sounded) = channel();
        drop(sounding);
        let started = tokio::time::Instant::now();
        sounded.wait(FIRST_SOUND).await;
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    /// #1451: zeros (the device not running yet) start nothing; the first sample does, and the primer stays.
    #[tokio::test]
    async fn the_primer_waits_through_zeros_for_a_sample_and_keeps_recording() {
        let (sounding, sounded) = channel();
        let primer = prime(sh("printf '\\000\\000\\000\\000'; sleep 0.3; printf '\\005\\000'; exec sleep 60"), sounding, Duration::from_secs(60));
        let mut waiting = Box::pin(sounded.clone().wait(Duration::from_secs(60)));
        assert!(futures_poll(&mut waiting).is_pending());
        let started = std::time::Instant::now();
        let mic = primer.await;
        assert!(mic.is_some(), "it holds the microphone on");
        assert!(started.elapsed() >= Duration::from_millis(250), "the zeros did not count");
        waiting.await;
    }

    #[tokio::test]
    async fn a_silent_or_missing_microphone_lets_the_speakers_be_followed() {
        let (sounding, sounded) = channel();
        assert!(prime(sh("exec sleep 60"), sounding, Duration::from_millis(50)).await.is_some(), "silent: after the cap");
        sounded.wait(Duration::ZERO).await;
        let (sounding, sounded) = channel();
        assert!(prime(Command::new(crate::missing::path("pw-record")), sounding, Duration::from_secs(60)).await.is_none());
        assert!(*sounded.0.borrow(), "nothing waits for a primer that never ran");
    }

    /// The canceller starts only after the primer, and the primer goes once the canceller told its status.
    #[tokio::test]
    async fn the_canceller_runs_behind_its_primer() {
        let (go, gone) = tokio::sync::oneshot::channel::<()>();
        let (told, status) = watch::channel(None);
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = started.clone();
        let task = Box::pin(async move {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            std::future::pending::<()>().await
        });
        let mut run = primed(async move { gone.await.ok().and(None) }, status, task);
        assert!(futures_poll(&mut run).is_pending());
        assert!(!started.load(std::sync::atomic::Ordering::SeqCst), "the primer is not through");
        go.send(()).unwrap();
        tokio::task::yield_now().await;
        assert!(futures_poll(&mut run).is_pending());
        assert!(started.load(std::sync::atomic::Ordering::SeqCst), "primed: the canceller starts");
        told.send_replace(Some(EchoStatus::Cancelled));
        assert!(futures_poll(&mut run).is_pending(), "it runs on without the primer");
    }

    fn futures_poll<F: std::future::Future + Unpin>(f: &mut F) -> std::task::Poll<F::Output> {
        let waker = std::task::Waker::noop();
        std::pin::Pin::new(f).poll(&mut std::task::Context::from_waker(waker))
    }
}
