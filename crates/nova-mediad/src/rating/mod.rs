// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Ratings off the service's main thread: MPRIS has no 👍 or 👎, so a
//! player that takes ratings does through an API of its own — YouTube
//! Music (Pear Desktop) now ([`pear`]); another player would be another
//! [`Rater`]. One worker reads a track's rating and presses the buttons;
//! a press can wait for the user (the player asks whether NovaOS may
//! control it), so it never holds up the players' signals.

pub mod pear;

use nova_media::Rating;
use std::sync::mpsc;

/// The player a job is for, as MPRIS names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub name: String,
    pub desktop: String,
    pub bus: String,
}

/// Read the rating of the track playing, or press 👍 or 👎 first.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: u64,
    pub who: Who,
    pub press: Option<Rating>,
}

pub trait Rater: Send {
    /// Whether `who` is a player this rater speaks to.
    fn takes(&self, who: &Who) -> bool;
    /// The rating of the track playing; `None` when the player takes no
    /// ratings now (its API is off or gone).
    fn read(&mut self) -> Option<Rating>;
    /// Presses 👍 or 👎, then reads the rating as it is now.
    fn press(&mut self, rating: Rating) -> Option<Rating>;
}

/// The worker's end for the service.
pub struct Worker {
    jobs: mpsc::Sender<Job>,
}

impl Worker {
    /// Starts the thread; `done` gets each job's player back with its rating.
    pub fn spawn(rater: impl Rater + 'static, done: impl FnMut(u64, Option<Rating>) -> bool + Send + 'static) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        std::thread::Builder::new().name("ratings".into()).spawn(move || run(rater, inbox, done))?;
        Ok(Self { jobs })
    }

    pub fn want(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(mut rater: impl Rater, inbox: mpsc::Receiver<Job>, mut done: impl FnMut(u64, Option<Rating>) -> bool) {
    while let Ok(first) = inbox.recv() {
        for job in latest(first, inbox.try_iter()) {
            let rating = match (rater.takes(&job.who), job.press) {
                (false, _) => None,
                (true, Some(press)) => rater.press(press),
                (true, None) => rater.read(),
            };
            if !done(job.id, rating) {
                return;
            }
        }
    }
}

/// Of the jobs waiting, each player's last read, and every press in turn.
fn latest(first: Job, more: impl Iterator<Item = Job>) -> Vec<Job> {
    let mut jobs = vec![first];
    for job in more {
        if job.press.is_none() {
            jobs.retain(|j| j.id != job.id || j.press.is_some());
        }
        jobs.push(job);
    }
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Takes players named «YouTube Music»; presses set the rating, as a toggle.
    struct Fake(Arc<Mutex<(Rating, usize)>>);

    impl Rater for Fake {
        fn takes(&self, who: &Who) -> bool {
            who.name == "YouTube Music"
        }
        fn read(&mut self) -> Option<Rating> {
            let mut s = self.0.lock().unwrap();
            s.1 += 1;
            Some(s.0)
        }
        fn press(&mut self, rating: Rating) -> Option<Rating> {
            let mut s = self.0.lock().unwrap();
            s.0 = if s.0 == rating { Rating::Indifferent } else { rating };
            Some(s.0)
        }
    }

    fn job(id: u64, name: &str, press: Option<Rating>) -> Job {
        Job { id, who: Who { name: name.into(), desktop: String::new(), bus: String::new() }, press }
    }

    #[test]
    fn reads_merge_but_presses_all_count() {
        let jobs = latest(job(1, "a", None), [job(1, "a", Some(Rating::Like)), job(1, "a", None), job(2, "b", None), job(1, "a", None)].into_iter());
        assert_eq!(jobs, [job(1, "a", Some(Rating::Like)), job(2, "b", None), job(1, "a", None)]);
    }

    #[test]
    fn only_players_it_takes_are_rated() {
        let state = Arc::new(Mutex::new((Rating::Indifferent, 0)));
        let (tx, rx) = mpsc::channel();
        let worker = Worker::spawn(Fake(state.clone()), move |id, r| tx.send((id, r)).is_ok()).unwrap();
        worker.want(job(1, "Firefox", None));
        assert_eq!(rx.recv().unwrap(), (1, None), "a browser takes no ratings");
        worker.want(job(2, "YouTube Music", None));
        assert_eq!(rx.recv().unwrap(), (2, Some(Rating::Indifferent)));
        worker.want(job(2, "YouTube Music", Some(Rating::Like)));
        assert_eq!(rx.recv().unwrap(), (2, Some(Rating::Like)));
        worker.want(job(2, "YouTube Music", Some(Rating::Like)));
        assert_eq!(rx.recv().unwrap(), (2, Some(Rating::Indifferent)), "👍 on 👍 takes it back");
        worker.want(job(1, "Firefox", Some(Rating::Like)));
        assert_eq!(rx.recv().unwrap(), (1, None));
        assert_eq!(state.lock().unwrap().1, 1, "a browser's jobs never reach the rater");
    }
}
