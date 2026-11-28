// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Making a voice from a recording, start to end: the recording goes up
//! (`cloning` with the new voice), then — only while the provider is still
//! processing it — its state is asked again after growing pauses
//! ([`Backoff`]: work with a definite end, not a poll), until it is ready
//! or failed (`cloned`). A voice still processing when the pauses run out
//! is reported as it is; the page lists it and asks again on its own.

use super::provider::Cloner;
use nova_voice::{CloneStatus, Event};
use std::{path::Path, sync::mpsc, time::Duration};

/// The pauses between asking again: the first, how each grows, the
/// longest, and how long in all.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    pub first: Duration,
    pub factor: f64,
    pub most: Duration,
    pub total: Duration,
}

impl Backoff {
    /// Soniox processes a voice in seconds: 1 s, then up to 8 s apart, for 3 minutes.
    pub const LIVE: Backoff = Backoff { first: Duration::from_secs(1), factor: 1.6, most: Duration::from_secs(8), total: Duration::from_secs(180) };

    /// The pauses, in order.
    pub fn pauses(self) -> impl Iterator<Item = Duration> {
        let mut next = self.first;
        let mut spent = Duration::ZERO;
        std::iter::from_fn(move || {
            if spent >= self.total {
                return None;
            }
            let pause = next.min(self.total - spent);
            spent += pause;
            next = next.mul_f64(self.factor).min(self.most);
            Some(pause)
        })
    }
}

/// Uploads `path` as voice `name` and follows it until it is made.
pub async fn clone(cloner: &dyn Cloner, name: &str, path: &Path, events: &mpsc::Sender<Event>, backoff: Backoff) {
    let mut voice = match cloner.create(name, path).await {
        Ok(voice) => voice,
        Err(why) => {
            let _ = events.send(Event::Failed(why));
            return;
        }
    };
    tracing::info!(status = ?voice.status, "speech: a cloned voice was made");
    let _ = events.send(Event::Cloning(voice.clone()));
    for pause in backoff.pauses() {
        if voice.status != CloneStatus::Processing {
            break;
        }
        tokio::time::sleep(pause).await;
        match cloner.status(&voice.id).await {
            Ok(now) => {
                if now != voice {
                    let _ = events.send(Event::Cloning(now.clone()));
                }
                voice = now;
            }
            // A missed answer is asked again after the next pause.
            Err(why) => tracing::warn!(why, "speech: cannot ask about a cloned voice"),
        }
    }
    let _ = events.send(Event::Cloned(voice));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::provider::Pending;
    use nova_voice::ClonedVoice;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    #[test]
    fn pauses_grow_to_their_cap_and_stop_in_time() {
        let pauses: Vec<u64> = Backoff::LIVE.pauses().map(|d| d.as_millis() as u64).collect();
        assert_eq!(&pauses[..5], [1000, 1600, 2560, 4096, 6553]);
        assert!(pauses[5..].iter().all(|&p| p <= 8000));
        assert_eq!(Backoff::LIVE.pauses().sum::<Duration>(), Duration::from_secs(180), "three minutes in all, then it ends");
    }

    /// Ready after `ready_after` questions; `refuse` refuses the upload.
    struct Fake {
        asked: AtomicUsize,
        ready_after: usize,
        refuse: bool,
        names: Mutex<Vec<String>>,
    }

    fn voice(status: CloneStatus) -> ClonedVoice {
        ClonedVoice { id: "v-1".into(), name: "Мой".into(), status, error: String::new() }
    }

    impl Cloner for Fake {
        fn list(&self) -> Pending<'_, Vec<ClonedVoice>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn create<'a>(&'a self, name: &'a str, _: &'a Path) -> Pending<'a, ClonedVoice> {
            self.names.lock().unwrap().push(name.into());
            let refuse = self.refuse;
            Box::pin(async move { if refuse { Err("Голос с таким именем уже есть".into()) } else { Ok(voice(CloneStatus::Processing)) } })
        }
        fn status<'a>(&'a self, _: &'a str) -> Pending<'a, ClonedVoice> {
            let n = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
            let status = if n >= self.ready_after { CloneStatus::Ready } else { CloneStatus::Processing };
            Box::pin(async move { Ok(voice(status)) })
        }
        fn delete<'a>(&'a self, _: &'a str) -> Pending<'a, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    fn run(fake: &Fake, backoff: Backoff) -> Vec<Event> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
        let (tx, rx) = mpsc::channel();
        rt.block_on(clone(fake, "Мой", Path::new("/s.wav"), &tx, backoff));
        drop(tx);
        rx.into_iter().collect()
    }

    #[test]
    fn a_voice_is_followed_until_it_is_ready_and_only_while_it_is_processed() {
        let fake = Fake { asked: AtomicUsize::new(0), ready_after: 3, refuse: false, names: Mutex::default() };
        let events = run(&fake, Backoff::LIVE);
        assert_eq!(events, [Event::Cloning(voice(CloneStatus::Processing)), Event::Cloning(voice(CloneStatus::Ready)), Event::Cloned(voice(CloneStatus::Ready))]);
        assert_eq!(fake.asked.load(Ordering::SeqCst), 3, "asked three times, then no more");

        let never = Fake { asked: AtomicUsize::new(0), ready_after: usize::MAX, refuse: false, names: Mutex::default() };
        let short = Backoff { first: Duration::from_millis(10), factor: 2.0, most: Duration::from_millis(40), total: Duration::from_millis(100) };
        let events = run(&never, short);
        assert_eq!(events.last(), Some(&Event::Cloned(voice(CloneStatus::Processing))), "still processing when the pauses ran out");
        assert!(never.asked.load(Ordering::SeqCst) <= 5);

        let refused = Fake { asked: AtomicUsize::new(0), ready_after: 1, refuse: true, names: Mutex::default() };
        assert_eq!(run(&refused, Backoff::LIVE), [Event::Failed("Голос с таким именем уже есть".into())]);
        assert_eq!(refused.asked.load(Ordering::SeqCst), 0);
    }
}
