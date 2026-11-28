// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Освободить место» page of the Помощник window, as a model: what
//! sessions and tasks left on the disk, by the service's sweep
//! ([`nova_agent::reclaim`]), grouped by kind, each kind ticked or not,
//! and the removal of what is ticked after a second press.
//!
//! The sweep may read a disk for minutes: it is asked on a connection and
//! a thread of its own ([`ask`]), never by the worker that shows the chat,
//! and the window is woken when it answers. Nothing is asked by itself:
//! opening the page looks once, «Проверить снова» looks again. No timeout:
//! the service sizes and removes as long as the disk takes.

use crate::words::reclaim as w;
use crate::BrainApp;
pub use nova_agent::reclaim::{Item, Kind, Report, Spared};
use nova_agent::{
    client::Client,
    wire::{Message, Request},
    Waker,
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
};

/// What runs now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Looking,
    Removing,
}

/// The page.
#[derive(Debug, Default)]
pub struct Reclaim {
    socket: PathBuf,
    pub open: bool,
    /// The service's last answer; `None` before it came.
    pub report: Option<Report>,
    /// Kinds the user left out of the removal.
    pub skipped: HashSet<Kind>,
    pub busy: Option<Busy>,
    /// «Удалить» was pressed once: the next press removes. Any other choice
    /// takes it back; nothing takes it back by time.
    pub confirm: bool,
    /// What the last removal did, or why the service did not answer.
    pub status: Option<String>,
    rx: Option<Receiver<Result<Report, String>>>,
}

/// A kind of leftover on the page: how many, how big, and why they may go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub count: usize,
    pub bytes: u64,
    /// The reason of the biggest, and the names of the first few.
    pub why: String,
    pub names: Vec<String>,
}

/// How many names a group's line shows.
const NAMES: usize = 4;

/// The kinds in the order the page lists them.
const ORDER: [Kind; 5] = [Kind::Target, Kind::Worktree, Kind::Sandbox, Kind::Branch, Kind::Other];

impl Reclaim {
    pub fn new(socket: PathBuf) -> Reclaim {
        Reclaim { socket, ..Reclaim::default() }
    }

    /// What can go, by kind.
    pub fn groups(&self) -> Vec<Group> {
        self.grouped(|_| true)
    }

    /// What stays, by kind: the count and the first reasons.
    pub fn spared(&self) -> Vec<Group> {
        let Some(r) = &self.report else { return Vec::new() };
        ORDER
            .iter()
            .filter_map(|&kind| {
                let of: Vec<_> = r.spared.iter().filter(|s| s.kind == kind).collect();
                let first = of.first()?;
                let names = of.iter().take(NAMES).map(|s| format!("{} — {}", name(&s.path, s.branch.as_deref()), s.why)).collect();
                Some(Group { kind, count: of.len(), bytes: 0, why: first.why.clone(), names })
            })
            .collect()
    }

    /// The ids and bytes a removal now would take.
    pub fn chosen(&self) -> (Vec<String>, u64) {
        let Some(r) = &self.report else { return (Vec::new(), 0) };
        let ticked = r.found.iter().filter(|i| !self.skipped.contains(&i.kind));
        ticked.fold((Vec::new(), 0), |(mut ids, bytes), i| {
            ids.push(i.id.clone());
            (ids, bytes + i.bytes)
        })
    }

    fn grouped(&self, keep: impl Fn(Kind) -> bool) -> Vec<Group> {
        let Some(r) = &self.report else { return Vec::new() };
        ORDER
            .iter()
            .filter(|&&k| keep(k))
            .filter_map(|&kind| {
                // The report lists the biggest first.
                let of: Vec<_> = r.found.iter().filter(|i| i.kind == kind).collect();
                let first = of.first()?;
                let names = of.iter().take(NAMES).map(|i| name(&i.path, i.branch.as_deref())).collect();
                Some(Group { kind, count: of.len(), bytes: of.iter().map(|i| i.bytes).sum(), why: first.why.clone(), names })
            })
            .collect()
    }
}

/// What a line calls an item: a branch by its name, a folder by its last
/// two parts (`NovaOS-…/foo/target` reads as `foo/target`).
fn name(path: &str, branch: Option<&str>) -> String {
    if let Some(b) = branch {
        return b.to_string();
    }
    let parts: Vec<&str> = path.trim_end_matches('/').rsplit('/').take(2).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// `request` on a connection of its own to the service at `socket`; the
/// report (or why there is none) comes on the receiver, and `wake` wakes
/// the window then.
fn ask(socket: PathBuf, request: Request, wake: Waker) -> Receiver<Result<Report, String>> {
    let (tx, rx) = channel();
    let send = tx.clone();
    let spawned = nova_jobs::spawn("nova-brain-reclaim", wake, move || {
        let got = Client::connect(&socket, None).and_then(|(mut client, _)| client.request(&request)).map_err(|e| e.to_string()).and_then(|m| match m {
            Message::Reclaimed { report } => Ok(*report),
            Message::Error { message } => Err(message),
            other => Err(format!("unexpected reply: {other:?}")),
        });
        let _ = send.send(got);
    });
    if let Err(err) = spawned {
        let _ = tx.send(Err(err.to_string()));
    }
    rx
}

impl BrainApp {
    pub fn reclaim(&self) -> &Reclaim {
        &self.reclaim
    }

    /// Show the page in place of the chat and the other pages; it looks
    /// at once.
    pub fn open_reclaim(&mut self) {
        self.open_reclaim_page();
        self.reclaim_look();
    }

    /// The page open on `report`, as if the service had just answered (a
    /// window's tests draw it so).
    pub fn show_reclaim(&mut self, report: Report) {
        self.open_reclaim_page();
        self.reclaim.report = Some(report);
    }

    fn open_reclaim_page(&mut self) {
        self.close_kit();
        self.profiles.hide();
        self.projects.close();
        self.close_tasks_page();
        self.reclaim.open = true;
        self.reclaim.status = None;
    }

    pub fn close_reclaim(&mut self) {
        let page = &mut self.reclaim;
        page.open = false;
        page.confirm = false;
    }

    /// Ask the service what can go; nothing while it is asked something.
    pub fn reclaim_look(&mut self) {
        if self.reclaim.busy.is_some() {
            return;
        }
        let page = &mut self.reclaim;
        page.confirm = false;
        page.busy = Some(Busy::Looking);
        page.rx = Some(ask(page.socket.clone(), Request::Reclaim { dry_run: true, ids: Vec::new() }, self.wake.clone()));
    }

    /// Tick a kind in or out of the removal.
    pub fn reclaim_toggle(&mut self, kind: Kind) {
        let page = &mut self.reclaim;
        if !page.skipped.remove(&kind) {
            page.skipped.insert(kind);
        }
        page.confirm = false;
    }

    /// «Удалить выбранное»: the first press asks «Точно?», the second
    /// removes what is ticked. Nothing when nothing is ticked or something runs.
    pub fn reclaim_remove(&mut self) {
        let page = &mut self.reclaim;
        let (ids, _) = page.chosen();
        if ids.is_empty() || page.busy.is_some() {
            return;
        }
        if !page.confirm {
            page.confirm = true;
            return;
        }
        page.confirm = false;
        page.busy = Some(Busy::Removing);
        page.rx = Some(ask(page.socket.clone(), Request::Reclaim { dry_run: false, ids }, self.wake.clone()));
    }

    /// The service's answer, if it came; true when it did.
    pub(crate) fn take_reclaim(&mut self) -> bool {
        let page = &mut self.reclaim;
        let Some(got) = page.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return false };
        page.rx = None;
        let removing = page.busy == Some(Busy::Removing);
        page.busy = None;
        match got {
            Ok(report) => {
                page.status = removing.then(|| w::removed(report.removed.len(), report.freed, &report.failed));
                page.report = Some(report);
            }
            Err(err) => page.status = Some(w::no_service(&err)),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: Kind, path: &str, bytes: u64) -> Item {
        Item { id: nova_agent::reclaim::id(kind, path, None), kind, path: path.into(), branch: None, bytes, why: format!("why {path}") }
    }

    fn page() -> Reclaim {
        let found = vec![item(Kind::Target, "/p/NovaOS-1/a/target", 900), item(Kind::Worktree, "/r/.nova/worktrees/s1", 50), item(Kind::Target, "/p/b/target", 100)];
        let spared = vec![Spared { kind: Kind::Worktree, path: "/r/.nova/worktrees/s2".into(), branch: Some("nova/s2".into()), why: "1 файл с изменениями".into() }];
        Reclaim { report: Some(Report { found, spared, ..Default::default() }), ..Reclaim::default() }
    }

    #[test]
    fn kinds_are_grouped_the_biggest_named_first() {
        let p = page();
        let groups = p.groups();
        assert_eq!(groups.iter().map(|g| (g.kind, g.count, g.bytes)).collect::<Vec<_>>(), [(Kind::Target, 2, 1000), (Kind::Worktree, 1, 50)]);
        assert_eq!(groups[0].names, ["a/target", "b/target"]);
        assert_eq!(groups[0].why, "why /p/NovaOS-1/a/target");
        assert_eq!(p.spared()[0].names, ["nova/s2 — 1 файл с изменениями"]);
    }

    #[test]
    fn only_ticked_kinds_go_and_only_after_a_second_press() {
        let mut p = page();
        p.skipped.insert(Kind::Target);
        assert_eq!(p.chosen(), (vec!["worktree:/r/.nova/worktrees/s1".to_string()], 50));
        p.skipped.clear();
        assert_eq!(p.chosen().1, 1050);
        assert_eq!(name("/a/b/", None), "a/b");
        assert_eq!(name("/r", Some("nova/s4")), "nova/s4");
    }
}
