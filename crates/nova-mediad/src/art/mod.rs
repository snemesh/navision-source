// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Covers off the service's main thread: one worker that fetches
//! ([`fetch`]) and decodes ([`decode`]) the cover each player asks for and
//! hands it back. Of the jobs waiting, only each player's latest is done
//! (skipping through tracks fetches the one that stays); the last few
//! covers are kept, so a track played again costs nothing.

pub mod decode;
pub mod fetch;

use fetch::Fetch;
use nova_media::{player::{LARGE_ROUND, SMALL_ROUND}, Art};
use std::{collections::VecDeque, sync::mpsc};

/// Covers kept, newest last.
const KEPT: usize = 8;

/// The cover of player `id` at `url`, wanted `large` and `small` pixels square.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: u64,
    pub url: String,
    pub large: u32,
    pub small: u32,
}

/// The worker's end for the service.
pub struct Worker {
    jobs: mpsc::Sender<Job>,
}

impl Worker {
    /// Starts the thread; `done` gets each job back with its cover (empty
    /// when it could not be read).
    pub fn spawn(fetch: impl Fetch + 'static, done: impl FnMut(Job, Art) -> bool + Send + 'static) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        std::thread::Builder::new().name("covers".into()).spawn(move || run(fetch, inbox, done))?;
        Ok(Self { jobs })
    }

    pub fn want(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

fn run(fetch: impl Fetch, inbox: mpsc::Receiver<Job>, mut done: impl FnMut(Job, Art) -> bool) {
    let mut kept: VecDeque<(String, u32, u32, Art)> = VecDeque::new();
    while let Ok(first) = inbox.recv() {
        for job in latest(first, inbox.try_iter()) {
            let art = match kept.iter().position(|(url, l, s, _)| *url == job.url && (*l, *s) == (job.large, job.small)) {
                Some(at) => {
                    let hit = kept.remove(at).expect("found above");
                    let art = hit.3.clone();
                    kept.push_back(hit);
                    art
                }
                None => {
                    let art = cover(&fetch, &job);
                    if kept.len() == KEPT {
                        kept.pop_front();
                    }
                    kept.push_back((job.url.clone(), job.large, job.small, art.clone()));
                    art
                }
            };
            if !done(job, art) {
                return;
            }
        }
    }
}

/// Of the jobs waiting, each player's last.
fn latest(first: Job, more: impl Iterator<Item = Job>) -> Vec<Job> {
    let mut jobs: Vec<Job> = vec![first];
    for job in more {
        jobs.retain(|j| j.id != job.id);
        jobs.push(job);
    }
    jobs
}

fn cover(fetch: &impl Fetch, job: &Job) -> Art {
    let squares = fetch.fetch(&job.url).and_then(|bytes| decode::squares(&bytes, &[(job.large, LARGE_ROUND), (job.small, SMALL_ROUND)]));
    match squares {
        Ok(mut s) if s.len() == 2 => {
            let small = s.pop();
            Art { large: s.pop(), small }
        }
        Ok(_) => Art::default(),
        Err(err) => {
            // Addresses can carry tokens: the host is enough.
            let host = job.url.split('/').nth(2).unwrap_or("");
            tracing::debug!(%err, host, "cannot read a cover");
            Art::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Serves a 4×4 PNG for `ok` addresses, counting fetches.
    struct Fake(Arc<Mutex<Vec<String>>>);

    impl Fetch for Fake {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
            self.0.lock().unwrap().push(url.into());
            if url.contains("ok") { Ok(decode::tests::png_of(4, 4, [255, 0, 0, 255], [255, 0, 0, 255])) } else { Err("404".into()) }
        }
    }

    fn job(id: u64, url: &str) -> Job {
        Job { id, url: url.into(), large: 4, small: 2 }
    }

    #[test]
    fn only_each_players_latest_job_is_done() {
        let jobs = latest(job(1, "a"), [job(2, "b"), job(1, "c"), job(1, "d")].into_iter());
        assert_eq!(jobs, [job(2, "b"), job(1, "d")]);
    }

    #[test]
    fn covers_come_back_decoded_and_are_kept() {
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let worker = Worker::spawn(Fake(fetched.clone()), move |job, art| tx.send((job, art)).is_ok()).unwrap();
        for j in [job(1, "https://ok/1"), job(2, "https://gone/2")] {
            worker.want(j.clone());
            let (back, art) = rx.recv().unwrap();
            assert_eq!(back, j);
            if j.id == 1 {
                assert_eq!((art.large.unwrap().size, art.small.unwrap().size), (4, 2));
            } else {
                assert_eq!(art, Art::default(), "a cover that cannot be read is none");
            }
        }
        worker.want(job(3, "https://ok/1"));
        let (_, art) = rx.recv().unwrap();
        assert!(art.small.is_some());
        assert_eq!(fetched.lock().unwrap().iter().filter(|u| u.ends_with("/1")).count(), 1, "the kept cover is not fetched again");
        worker.want(Job { large: 3, ..job(3, "https://ok/1") });
        assert_eq!(rx.recv().unwrap().1.large.unwrap().size, 3, "another size is drawn again");
    }
}
