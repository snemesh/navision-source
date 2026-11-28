// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the board page says of the board, worked out without drawing:
//! each work's line in the plan — where it stands in plain words and who
//! does it, by the name the sidebar gives its task — the panel's line of
//! the same, the plan's progress, who wrote a note, who hears a note being
//! written, and which other open work changes the same files.

use super::{BoardPage, Stand, Told, Work};
use crate::words::board as w;
use crate::BrainApp;
use nova_agent::board::{stand::overlap, Kind};

/// How a work's line is coloured: by what it asks of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Done, ended, or waiting for others: nothing to do.
    Quiet,
    Doing,
    /// It waits for the user.
    Waits,
    /// It may start.
    Ready,
}

/// The panel's line of where its work stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelLine {
    pub said: String,
    pub tone: Tone,
    /// Its task, when it is among the sessions: its id, and whether it waits for the user's answer.
    pub task: Option<(u64, bool)>,
}

/// A work's line in the plan.
#[derive(Debug, Clone)]
pub struct Line<'a> {
    pub work: &'a Work,
    /// Where it stands, in a few words.
    pub said: String,
    pub tone: Tone,
}

impl BoardPage {
    /// The works shown: ended ones only when asked for.
    pub fn shown(&self) -> Vec<&Work> {
        let Some(v) = &self.view else { return Vec::new() };
        v.works.iter().filter(|w| self.ended || !w.item.over()).collect()
    }

    /// How many works ended and are not shown unless asked for.
    pub fn ended_count(&self) -> usize {
        self.view.as_ref().map_or(0, |v| v.works.iter().filter(|w| w.item.over()).count())
    }

    /// The plan's progress: reached, of the works not dropped.
    pub fn progress(&self) -> (u32, u32) {
        let Some(v) = &self.view else { return (0, 0) };
        let all = v.works.iter().filter(|w| w.stand != Stand::Dropped).count() as u32;
        (v.works.iter().filter(|w| w.stand == Stand::Reached).count() as u32, all)
    }

    /// The works before `work` not over yet (reached or dropped).
    fn waits_for(&self, work: &Work) -> Vec<String> {
        let Some(v) = &self.view else { return Vec::new() };
        let over = |id: &String| v.works.iter().find(|o| &o.item.id == id).is_none_or(|o| !o.stand.open());
        work.item.after.iter().filter(|id| !over(id)).cloned().collect()
    }

    /// The works a note may be for: those work is still owed on.
    pub fn open_works(&self) -> Vec<&Work> {
        self.view.as_ref().map_or(Vec::new(), |v| v.works.iter().filter(|w| w.stand.open()).collect())
    }

    /// The works another may come after: those not ended for good.
    pub fn plan_works(&self) -> Vec<&Work> {
        self.view.as_ref().map_or(Vec::new(), |v| v.works.iter().filter(|w| !w.item.over()).collect())
    }

    /// The work the panel shows, as the board holds it.
    pub fn panel_work(&self) -> Option<&Work> {
        let id = self.panel.as_ref()?.work.as_deref()?;
        self.view.as_ref()?.works.iter().find(|w| w.item.id == id)
    }
}

impl BrainApp {
    /// The name of session `id`'s task, as the sidebar gives it.
    fn board_task(&self, id: u64) -> String {
        self.sessions.iter().find(|s| s.id == id).map(|s| s.title.trim()).filter(|t| !t.is_empty()).map_or_else(|| w::task_gone(id), String::from)
    }

    /// The plan's lines.
    pub fn board_lines(&self) -> Vec<Line<'_>> {
        let page = &self.board;
        page.shown()
            .into_iter()
            .map(|work| {
                let task = || work.item.session.map(|s| format!("«{}»", self.board_task(s))).unwrap_or_default();
                let (said, tone) = match work.stand {
                    Stand::Reached => (w::stand_done().to_string(), Tone::Quiet),
                    Stand::AtWork => (w::stand_doing(&task()), Tone::Doing),
                    Stand::Waits => (w::stand_waits().to_string(), Tone::Waits),
                    Stand::Rests => (w::stand_rests().to_string(), Tone::Quiet),
                    Stand::Ready => (w::stand_ready().to_string(), Tone::Ready),
                    Stand::Planned => (w::stand_after(&w::works(&page.waits_for(work))), Tone::Quiet),
                    Stand::Dropped => (w::stand_dropped().to_string(), Tone::Quiet),
                    Stand::Gone => (w::stand_gone().to_string(), Tone::Waits),
                    Stand::Unknown => ("?".to_string(), Tone::Quiet),
                };
                Line { work, said, tone }
            })
            .collect()
    }

    /// The panel's line of where its work stands, and its task when it has
    /// one (`true`: it waits for the user's answer).
    pub fn board_panel_line(&self) -> Option<PanelLine> {
        let page = &self.board;
        let work = page.panel_work()?;
        let session = work.item.session;
        let task = || session.map(|s| self.board_task(s)).unwrap_or_default();
        let line = match work.stand {
            Stand::Reached if session.is_some() => (w::line_done(&task()), Tone::Quiet),
            Stand::Reached => (w::stand_done().to_string(), Tone::Quiet),
            Stand::AtWork => (w::line_doing(&task()), Tone::Doing),
            Stand::Waits => (w::line_waits(&task()), Tone::Waits),
            Stand::Rests => (w::line_rests(&task()), Tone::Quiet),
            Stand::Ready => (w::line_ready().to_string(), Tone::Ready),
            Stand::Planned => (w::line_after(&w::works(&page.waits_for(work))), Tone::Quiet),
            Stand::Dropped => (w::stand_dropped().to_string(), Tone::Quiet),
            Stand::Gone => (w::stand_gone().to_string(), Tone::Waits),
            Stand::Unknown => return None,
        };
        // A task still among the sessions can be opened.
        let open = session.filter(|s| self.sessions.iter().any(|i| i.id == *s)).map(|s| (s, work.stand == Stand::Waits));
        Some(PanelLine { said: line.0, tone: line.1, task: open })
    }

    /// What a started work is for and when it is done: its session's
    /// ledger holds them now.
    pub fn board_panel_goal(&self) -> Option<(String, String)> {
        let session = self.board.panel_work()?.item.session?;
        let goal = self.sessions.iter().find(|s| s.id == session)?.goal.as_ref()?;
        Some((goal.goal.clone(), goal.done_when.clone()))
    }

    /// Another open work that changes what the panel's work would: «w2
    /// тоже правит …». The first one found.
    pub fn board_overlap(&self) -> Option<String> {
        let page = &self.board;
        let panel = page.panel.as_ref().filter(|p| !p.ended)?;
        let mine = super::form::paths(panel.owns.text());
        page.view.as_ref()?.works.iter().filter(|o| Some(&o.item.id) != panel.work.as_ref() && o.stand.open()).find_map(|other| {
            let shared = other.item.owns.iter().find(|theirs| mine.iter().any(|m| overlap(m, theirs)))?;
            Some(w::overlap(&other.item.id, shared))
        })
    }

    /// Who wrote a note: the user, the project's dispatcher, a task by its name.
    pub fn board_author(&self, told: &Told) -> String {
        let Some(s) = told.note.author.session else { return w::you().into() };
        match self.sessions.iter().find(|i| i.id == s) {
            Some(i) if i.role == nova_agent::wire::Role::Dispatcher => w::dispatcher().into(),
            Some(_) => w::task_named(&self.board_task(s)),
            None => w::task_gone(s),
        }
    }

    /// What the note being written is, and who hears it and when.
    pub fn board_sees(&self) -> String {
        let page = &self.board;
        let note = &page.note;
        let help = match note.kind {
            Kind::Contract => w::contract_help(),
            Kind::Finding => w::finding_help(),
            Kind::Decision | Kind::Unknown => w::decision_help(),
        };
        let loud = matches!(note.kind, Kind::Contract | Kind::Finding);
        let works = page.open_works();
        let session = |id: &String| works.iter().find(|w| &w.item.id == id)?.item.session;
        let tasks: Vec<String> = note.for_items.iter().filter_map(session).map(|s| format!("«{}»", self.board_task(s))).collect();
        let who = match (tasks.is_empty(), loud) {
            (true, true) => w::sees_all().to_string(),
            (true, false) => w::sees_all_quiet().to_string(),
            (false, true) => w::sees(&w::works(&tasks)),
            (false, false) => w::sees_quiet(&w::works(&tasks)),
        };
        format!("{help} {who}")
    }

    /// The name of the project whose board is shown.
    pub fn board_name(&self) -> String {
        let page = &self.board;
        let named = page.view.as_ref().map(|v| v.name.clone()).filter(|n| !n.is_empty());
        named.or_else(|| self.known_project(&page.project).map(|p| p.name)).unwrap_or_else(|| page.project.clone())
    }

    /// The sidebar's word for project `project`'s board: «1/5»; `None`
    /// while nothing is written on it (the project's menu opens it then).
    pub fn board_tally(&self, project: &str) -> Option<String> {
        let t = self.board.tallies.get(project).filter(|t| !t.empty)?;
        Some(format!("{}/{}", t.reached, t.works))
    }
}
