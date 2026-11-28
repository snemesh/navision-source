// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The real MCP tools read the sample's board and seeded reports. Each cited report keeps its text for later
//! inspection. Samples do not invent shell output, edits or goal acceptance from a task's words.

use super::{World, DISPATCHER};
use nova_agent::{project_summary::{Baseline, Evidence, Header, Note, ProjectSummary, Task, Work}, wire::{Message, SessionInfo, State}, Brief};
use std::collections::{BTreeSet, HashMap};

#[derive(Default)]
pub(super) struct Samples {
    reports: HashMap<u64, Vec<Evidence>>,
    latest: Baseline,
    version: u64,
}

impl Samples {
    fn turn(&mut self, info: &SessionInfo, b: &Brief) -> Option<Evidence> {
        let (ok, text) = match (&b.error, &b.state) {
            (Some(e), _) => (false, e),
            (None, State::Idle | State::Asleep) if !b.text.is_empty() => (true, &b.text),
            _ => return None,
        };
        let reports = self.reports.entry(info.id).or_default();
        if let Some(old) = reports.last().filter(|e| e.text == *text && e.ok == Some(ok)) { return Some(old.clone()); }
        let entry = Evidence { seq: reports.len() as u64 + 1, at: info.updated, text: text.clone(), ok: Some(ok) };
        reports.push(entry.clone());
        Some(entry)
    }

    /// Cases retain one baseline. Comparing the seeded facts makes reads alone leave both version and time intact.
    fn answer(&mut self, profile: Option<&str>, view: ProjectSummary, since: Option<&str>) -> Message {
        let reply = self.latest.read(profile, since, view, || {
            self.version += 1;
            format!("sample-{}", self.version)
        });
        Message::ProjectSummary { summary: Box::new(reply) }
    }
}

impl World {
    fn own_tree(&self) -> BTreeSet<u64> {
        let mut ids = BTreeSet::from([DISPATCHER]);
        loop {
            let before = ids.len();
            for (i, _) in &self.sessions {
                if i.parent.is_some_and(|p| ids.contains(&p)) { ids.insert(i.id); }
            }
            if ids.len() == before { return ids; }
        }
    }

    pub(super) fn project_summary(&mut self, dispatcher: u64, since: Option<&str>) -> Result<Message, String> {
        if dispatcher != DISPATCHER { return Err(format!("no dispatcher {dispatcher}")); }
        let mut view = ProjectSummary { dispatcher, ..Default::default() };
        if let Some((name, board)) = &self.board {
            let board = self.board_view(board, name);
            view.project = Some(board.project);
            view.name = board.name;
            view.board = Some(Header { revision: board.revision, goal: board.goal, ..Default::default() });
            view.works = board.works.into_iter().map(|w| Work {
                id: w.item.id, title: w.item.title, goal: w.item.goal, done_when: w.item.done_when, after: w.item.after,
                owns: if w.hidden { Vec::new() } else { w.item.owns }, stand: w.stand, session: w.item.session, at: w.item.at,
                judgment: w.item.archived_judgment, hidden: w.hidden,
            }).collect();
            view.notes = board.notes.into_iter().map(|n| Note { id: n.note.id, kind: n.note.kind, text: n.note.text,
                for_items: n.note.for_items, at: n.note.at, hidden: n.hidden }).collect();
        }
        let profile = self.info(DISPATCHER).and_then(|i| i.profile.clone());
        let own = self.own_tree();
        for (info, b) in &self.sessions {
            if info.id == DISPATCHER || view.project.is_none() && !own.contains(&info.id) { continue; }
            let hidden = info.profile != profile && (self.secretary || !own.contains(&info.id));
            let mut task = Task { id: info.id, parent: info.parent, state: b.state, updated: info.updated,
                waits: info.waits_for_user(), pending: b.pending.len(), status: b.goal.as_ref().map(|g| g.status), hidden, ..Default::default() };
            if !hidden {
                task.title.clone_from(&b.title);
                task.ask = b.asks.clone().or_else(|| b.pending.first().map(|p| p.what.clone()));
                task.next = b.step().unwrap_or_default().to_string();
                task.turn = self.summaries.turn(info, b);
                if let Some(entry) = &mut task.turn { entry.text = nova_agent::cut(&entry.text, nova_agent::ledger::NOTE_CHARS); }
                task.journal_seq = task.turn.as_ref().map_or(0, |e| e.seq);
                if let Some(g) = &b.goal {
                    (task.goal, task.done_when, task.judgment) = (g.goal.clone(), g.done_when.clone(), g.notes.last().cloned());
                }
            }
            view.as_of = view.as_of.max(info.updated);
            view.tasks.push(task);
        }
        Ok(self.summaries.answer(profile.as_deref(), view, since))
    }

    pub(super) fn project_evidence(&self, dispatcher: u64, id: u64, seq: u64) -> Result<Message, String> {
        let visible = self.summaries.latest.snapshot().is_some_and(|v| v.tasks.iter().any(|t| t.id == id && !t.hidden));
        if dispatcher != DISPATCHER || self.info(id).is_none() || !visible { return Err("no visible report for that session".into()); }
        let entry = self.summaries.reports.get(&id).and_then(|r| r.iter().find(|e| e.seq == seq)).ok_or("no such recorded report")?;
        Ok(Message::Said { text: entry.text.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::{Setup, Update};
    use nova_agent::wire::Request;
    use serde_json::json;

    #[test]
    fn a_status_case_can_check_exactly_what_its_secretary_read_before_and_after_a_turn() {
        let setup: Setup = serde_json::from_value(json!({"secretary":true, "project":"Shop",
            "tasks":[{"id":5,"state":"idle","text":"first report"}, {"id":6,"state":"idle","text":"private","profile":"Other"}]})).unwrap();
        let mut world = World::new(&setup, "codex", None).unwrap();
        let summary = |w: &mut World, since| match w.handle(Request::ProjectSummary { dispatcher: DISPATCHER, since }) {
            Message::ProjectSummary { summary } => *summary,
            other => panic!("{other:?}"),
        };
        let initial = summary(&mut world, None);
        let seq = initial.tasks[0].turn.as_ref().unwrap().seq;
        assert!(initial.full && initial.tasks[1].hidden && !initial.render().contains("private"));
        let patch: Update = serde_json::from_value(json!({"task":{"id":5,"text":"second report"}})).unwrap();
        world.apply(&[patch]).unwrap();
        let changed = summary(&mut world, Some(initial.version));
        assert!(!changed.full && changed.tasks.len() == 1 && changed.render().contains("second report"));
        let record = |w: &mut World, id| w.handle(Request::ProjectEvidence { dispatcher: DISPATCHER, id, seq });
        assert!(matches!(record(&mut world, 5), Message::Said { text } if text == "first report"));
        assert!(matches!(record(&mut world, 6), Message::Error { .. }));
    }
}
