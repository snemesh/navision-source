// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! App-owned dispatcher form and its on-demand workers; no work is done in draw.
use nova_app::{Waker, worker::{Worker, Order}};
use nova_brain::dispatcher_page::{Page, Job, worker::{Reply, run}};

pub struct Local {
    pub page: Page,
    /// The page's own jobs, in turn: the service, the disk.
    worker: Worker<Job, Reply>,
    /// Jobs that ask a program outside ([`Job::outside`]: the agent's CLI, `tg`), in turn among themselves: one that
    /// waits for the network or a locked keyring holds only the connections, not a path's facts or a save (#2252).
    outside: Worker<Job, Reply>,
    started: bool,
}
impl Local {
    pub fn new(wake: Waker) -> Self { Self::with(wake, run) }
    /// With `run` doing the jobs (a stand-in in tests).
    fn with(wake: Waker, run: impl Fn(Job) -> Reply + Send + Sync + Clone + 'static) -> Self {
        Self { page: Page::default(), worker: Worker::new("settings-dispatcher", Order::InTurn, wake.clone(), run.clone()),
            outside: Worker::new("settings-dispatcher-outside", Order::InTurn, wake, run), started: false }
    }
    pub fn shown(&mut self) {
        if !self.started { self.started = true; self.page.open(); } else { self.page.refresh(); }
        self.flush();
    }
    /// Jobs still running (a draft being written at close).
    pub fn busy(&self) -> bool { self.worker.busy() || self.outside.busy() }
    pub fn flush(&mut self) { for job in self.page.take_jobs() { self.give(job); } }
    /// `job` to the worker it belongs to.
    fn give(&self, job: Job) { if job.outside() { self.outside.push(job); } else { self.worker.push(job); } }
    pub fn pump(&mut self) -> bool {
        let mut answers = self.worker.answers(); answers.extend(self.outside.answers());
        let changed = !answers.is_empty();
        for answer in answers { self.page.receive(answer); }
        self.flush(); changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::dispatcher_page::worker::{Answer, Kind, Work};
    use std::sync::{Arc, Mutex, mpsc::channel};
    /// How long the test waits for a job that must come at once, on a loaded machine.
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

    /// #2252: while the check of connections waits (`tg status` at a locked keyring), a job of the page itself —
    /// the facts of a path just added to «Знания» — is answered, not queued behind it.
    #[test]
    fn a_waiting_connections_check_does_not_hold_the_facts_of_a_path() {
        let gate = Arc::new(Mutex::new(()));
        let held = gate.lock().unwrap();
        let (tx, rx) = channel();
        let (g, tx) = (gate.clone(), Arc::new(Mutex::new(tx)));
        let local = Local::with(nova_app::prints::waker(), move |job: Job| {
            if job.outside() { drop(g.lock().unwrap()); }
            let _ = tx.lock().unwrap().send(job.outside());
            Reply { scope: job.scope, seq: job.seq, kind: job.kind, result: Ok(Answer::Done(String::new())) }
        });
        // As the tab «Знания» asks: the connections first, then the facts of the path added.
        local.give(Job { scope: String::new(), seq: 0, kind: Kind::Connections, work: Work::Connections(None) });
        local.give(Job { scope: String::new(), seq: 0, kind: Kind::Facts, work: Work::Facts(None, vec!["docs/first.md".into()]) });
        assert_eq!(rx.recv_timeout(PATIENCE), Ok(false), "the facts are done while the connections still wait");
        assert!(local.busy(), "the check of connections still runs");
        drop(held);
        assert_eq!(rx.recv_timeout(PATIENCE), Ok(true));
    }
}
