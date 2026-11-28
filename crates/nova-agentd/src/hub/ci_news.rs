// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! CI that failed on a repository's default branch, told as news to each
//! dispatcher with open work ([`Hub::open_tasks`]) in that repository: one
//! line in its updates, the latest failure standing for those not told yet.
//!
//! 2026-11-18 (acceptance of 614, B2): a dispatcher declined rounds waiting
//! for the news of an install (`check_back 0`); CI on main failed, so no
//! install was coming, and the event came in through the runner's door
//! (`nova-ctl agent event`) — but only repeating tasks waiting for it took
//! GitHub events ([`super::trigger`]), so the service dropped it and the
//! dispatcher heard nothing. Only the fallback round it is given over open
//! work ([`super::rounds`]) would still wake it, on its own clock.
//!
//! The event comes as it does for repeats: no poll and no timer. Which
//! repository a task's folder is, git says on the same thread that finds
//! the repeats ([`super::trigger`]); a dispatcher is matched by its tasks'
//! folders, so a project's dispatcher hears only of its project's work and a
//! dispatcher with no work in the repository is not woken. Each event is
//! told once per dispatcher by its key ([`GithubEvent::key`]): GitHub, or a
//! job run again, delivering it twice wakes nobody twice, over a restart
//! too (the keys are kept with the updates, [`super::promises`]). A
//! dispatcher that itself waits for such events by a repeat is told by its
//! run. The line says only that this commit goes no further while red:
//! whose breakage it is and what it means for a goal is the dispatcher's
//! to judge. The commit's message and author are not told: anyone with a
//! push may have written them.

use super::Hub;
use crate::words::tasks as say;
use nova_agent::{trigger::GithubEvent, wire::Role};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, time::Instant};

/// How many failures a dispatcher remembers as told: GitHub delivers an
/// event again within minutes, never after a dozen others.
const REMEMBERED: usize = 16;

/// A dispatcher's news of CI on a default branch, kept with its updates.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct CiNews {
    /// The line not told yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line: Option<String>,
    /// The events' keys told or queued, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keys: Vec<String>,
}

impl CiNews {
    pub fn is_empty(&self) -> bool {
        self.line.is_none() && self.keys.is_empty()
    }

    /// Whether a line waits to be told.
    pub fn waits(&self) -> bool {
        self.line.is_some()
    }

    /// The line to tell, once.
    pub fn take(&mut self) -> Option<String> {
        self.line.take()
    }

    /// Event `key`'s `line`: `false` when it was told or queued already.
    pub(super) fn queue(&mut self, key: String, line: String) -> bool {
        if self.keys.contains(&key) {
            return false;
        }
        if self.keys.len() >= REMEMBERED {
            self.keys.remove(0);
        }
        self.keys.push(key);
        self.line = Some(line);
        true
    }
}

/// Open work of a dispatcher whose folder's repository is to be found.
pub(super) struct Watch {
    pub dispatcher: u64,
    pub task: u64,
    pub dir: PathBuf,
}

impl Hub {
    /// Each dispatcher's open work, to be matched with a CI event's
    /// repository off the actor ([`super::trigger`]).
    pub(super) fn ci_watching(&self) -> Vec<Watch> {
        let dispatchers: Vec<u64> = self.sessions.values().filter(|s| s.info.role == Role::Dispatcher).map(|s| s.info.id).collect();
        let mut out = Vec::new();
        for d in dispatchers {
            for task in self.open_tasks(d) {
                if let Some(s) = self.sessions.get(&task) {
                    out.push(Watch { dispatcher: d, task, dir: PathBuf::from(&s.info.cwd) });
                }
            }
        }
        out
    }

    /// CI failed on `event`'s default branch; `found`: (dispatcher, task)
    /// of the open work in its repository. Each such dispatcher is told once.
    pub fn on_ci_failed_for(&mut self, event: GithubEvent, found: Vec<(u64, u64)>, _now: Instant) {
        let key = event.key();
        let mut by: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (d, t) in found {
            by.entry(d).or_default().push(t);
        }
        let sha = event.sha.get(..8).unwrap_or(&event.sha).to_string();
        let mut told = 0;
        for (d, mut tasks) in by {
            let Some(slot) = self.sessions.get_mut(&d) else { continue };
            // Its own repeat waits for such events: its run tells it.
            if slot.info.repeat.as_ref().is_some_and(|r| r.waits_for(&event)) {
                continue;
            }
            tasks.sort_unstable();
            tasks.dedup();
            let ids = tasks.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
            let line = say::ci_failed_main(&event.workflow, &event.branch, &sha, &event.url, &ids);
            if !slot.updates.ci_failed(key.clone(), line) {
                tracing::info!(d, key, "CI on the default branch told already: delivered again");
                continue;
            }
            // News for work it declined rounds for until news (`check_back 0`).
            slot.round.news();
            told += 1;
        }
        self.keep_promises();
        tracing::info!(key, repo = event.repo, dispatchers = told, "CI failed on the default branch: told to the dispatchers of its open work");
    }
}

#[cfg(test)]
mod tests;
