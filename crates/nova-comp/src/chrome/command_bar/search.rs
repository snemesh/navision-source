// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar's search, off the main thread: a worker holds the
//! entries' [`nova_search::Index`] and answers each query with the rows
//! found, through the event loop. It starts with the bar and ends when the
//! bar closes and its jobs' sender goes; jobs that pile up while it works
//! are taken together, so only the newest query is answered.

use nova_search::{Entry, Index};
use smithay::reexports::calloop::channel;
use std::sync::mpsc;

/// What the worker is asked.
enum Job {
    /// New entries, numbered: answers name the entries they found rows in.
    Entries { version: u64, entries: Vec<Entry> },
    /// The query typed, numbered: an answer to an older one is stale.
    Query { gen: u64, text: String },
}

/// The rows found for query `gen` among entries `version`: indices into them.
#[derive(Debug)]
pub struct Found {
    pub version: u64,
    pub gen: u64,
    pub hits: Vec<usize>,
}

/// The bar's link to its worker.
pub struct Worker {
    jobs: mpsc::Sender<Job>,
}

impl Worker {
    /// A worker answering through `answers`; `None` when no thread starts.
    pub fn start(answers: channel::Sender<Found>, limit: usize) -> Option<Self> {
        let (jobs, inbox) = mpsc::channel();
        let spawned = nova_panic::spawn("nova-search", move || run(&inbox, &answers, limit));
        match spawned {
            Ok(_) => Some(Self { jobs }),
            Err(err) => {
                tracing::warn!(%err, "the command bar cannot search");
                None
            }
        }
    }

    pub fn entries(&self, version: u64, entries: Vec<Entry>) {
        let _ = self.jobs.send(Job::Entries { version, entries });
    }

    pub fn query(&self, gen: u64, text: &str) {
        let _ = self.jobs.send(Job::Query { gen, text: text.to_owned() });
    }
}

/// The worker: waits for jobs, searches after each batch, ends with the bar.
fn run(inbox: &mpsc::Receiver<Job>, answers: &channel::Sender<Found>, limit: usize) {
    let mut index = Index::default();
    let mut version = 0;
    let mut query: Option<(u64, String)> = None;
    while let Ok(first) = inbox.recv() {
        let mut changed = false;
        for job in std::iter::once(first).chain(inbox.try_iter()) {
            match job {
                Job::Entries { version: v, entries } => {
                    index = Index::new(entries);
                    version = v;
                }
                Job::Query { gen, text } => query = Some((gen, text)),
            }
            changed = true;
        }
        if let (true, Some((gen, text))) = (changed, &query) {
            let hits = index.search(text, limit);
            if answers.send(Found { version, gen: *gen, hits }).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_answers_the_newest_query_and_ends_with_its_sender() {
        let (answers, inbox) = channel::channel();
        let worker = Worker::start(answers, 3).expect("a thread");
        worker.entries(1, vec![Entry { title: "Терминал".into(), ..Default::default() }, Entry { title: "Файлы".into(), suggest: Some(0), ..Default::default() }]);
        worker.query(7, "тер");
        let mut found = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            // The calloop channel is an mpsc channel underneath.
            match inbox.try_recv() {
                Ok(f) if f.gen == 7 => {
                    found = Some(f);
                    break;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
        let found = found.expect("an answer");
        assert_eq!((found.version, found.hits), (1, vec![0]));
        drop(worker);
    }
}
