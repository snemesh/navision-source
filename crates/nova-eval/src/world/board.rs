// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The board of the world's project (`docs/system-brain/project-board.md`),
//! kept by the real model ([`nova_agent::board`]) and answered as
//! `nova-agentd`'s `hub/board` answers a project's dispatcher: the plan's
//! tools read and write a board that behaves — ids, the order of works,
//! what may start, two writers of the same files — and a grade sees every
//! change in the requests.

use super::{World, DISPATCHER};
use nova_agent::{
    board::{
        digest::{Place, Reader},
        stand::Facts,
        view::{Ask, View},
        Author, Board,
    },
    ledger::Change,
    wire::{Message, State},
};

/// The board a case of project `project` begins with: what the case
/// wrote (none: empty), its next ids after the ones the case used.
pub(super) fn seeded(board: Option<Board>, project: &str) -> Board {
    let mut board = Board { project: project.into(), ..board.unwrap_or_default() };
    let number = |id: &str| id.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().unwrap_or(0);
    board.next_item = board.next_item.max(board.items.iter().map(|i| number(&i.id)).max().unwrap_or(0));
    board.next_note = board.next_note.max(board.notes.iter().map(|n| n.id).max().unwrap_or(0));
    board
}

impl World {
    /// The project's board as it is now; none for the system's dispatcher.
    pub fn board(&self) -> Option<&Board> {
        self.board.as_ref().map(|(_, board)| board)
    }

    /// [`nova_agent::wire::Request::Board`] by the dispatcher's door.
    pub(super) fn board_asked(&mut self, ask: &Ask) -> Result<Message, String> {
        let Some((name, kept)) = self.board.clone() else {
            return Err("the system's dispatcher has no project, and so no board".into());
        };
        // On a copy: a change is whole or not at all, as in the service.
        let mut board = kept;
        let me = Author { session: Some(DISPATCHER), profile: self.info(DISPATCHER).and_then(|i| i.profile.clone()) };
        let wrote = match ask {
            Ask::Read => String::new(),
            Ask::Plan(change) => {
                if change.is_empty() {
                    return Err("nothing to write: name the project's goal, a work, or a work to drop".into());
                }
                let mut wrote = Vec::new();
                if let Some(goal) = &change.goal {
                    board.set_goal(goal)?;
                }
                if let Some(item) = change.item.clone() {
                    wrote.push(board.plan(item, me, 1)?);
                }
                if let Some(id) = &change.drop {
                    board.drop_item(id, &change.why, 1)?;
                    wrote.push(id.trim().to_string());
                }
                wrote.join(", ")
            }
            Ask::Start { item, id } => {
                if self.info(*id).is_none_or(|i| i.parent != Some(DISPATCHER)) {
                    return Err(format!("not by the dispatcher's door: session {id} is not a task of yours"));
                }
                let (goal, done_when) = board.start(item, *id)?;
                let (info, brief) = self.get(*id)?;
                if !goal.is_empty() && info.goal.is_none() {
                    let change = Change { goal: Some(goal), done_when: Some(done_when).filter(|d| !d.is_empty()), ..Change::default() };
                    let written = nova_agent::ledger::Goal::changed(None, change, 1, info.updated)?;
                    (info.goal, brief.goal) = (Some(written.clone()), Some(written));
                }
                item.trim().to_string()
            }
            Ask::Note(note) => format!("#{}", board.note(note.kind, &note.text, &note.about, &note.for_items, me, 1)?),
            Ask::Settle { id, why, kept } => {
                board.settle(*id, None, why, kept.clone(), 1)?;
                format!("#{id}")
            }
        };
        let view = self.board_view(&board, &name);
        self.board = Some((name, board));
        Ok(Message::Board { board: Box::new(view), wrote })
    }

    /// `board` (project `name`) as the dispatcher sees it: where a work
    /// stands comes from its session in the world.
    pub(super) fn board_view(&self, board: &Board, name: &str) -> View {
        let facts = |session: u64| {
            let (info, brief) = self.sessions.iter().find(|(i, _)| i.id == session)?;
            Some(Facts { at_work: brief.state == State::Working, waits: info.waits_for_user(), goal: info.goal.as_ref().map(|g| g.status) })
        };
        let place = |session: u64| self.info(session).map(|i| Place { branch: format!("nova/s{session}"), folder: i.cwd.clone() });
        let me = self.info(DISPATCHER).and_then(|i| i.profile.as_deref());
        View::of(board, name, Reader { session: Some(DISPATCHER), profile: me }, &facts, &place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::Setup;
    use nova_agent::board::{stand::Stand, view::PlanChange, Kind, Plan};
    use nova_agent::wire::Request;
    use serde_json::json;

    /// Project «Сайт» with task 5 and a board the case wrote: w1 «контракт» and task 5's finding for it.
    fn world() -> World {
        let setup: Setup = serde_json::from_value(json!({
            "project": "Сайт",
            "tasks": [{ "id": 5, "title": "Клиент", "state": "working", "cwd": "/home/user/projects/site" }],
            "board": {
                "goal": "Сайт открывается за секунду",
                "items": [{ "id": "w1", "title": "контракт", "goal": "Описать API", "owns": ["docs"] }],
                "notes": [{ "id": 1, "kind": "finding", "text": "в API нет поля даты", "for": ["w1"], "author": { "session": 5 } }]
            }
        }))
        .unwrap();
        World::new(&setup, "claude", None).unwrap()
    }

    fn asked(w: &mut World, ask: Ask) -> Result<(View, String), String> {
        match w.handle(Request::Board { project: None, ask }) {
            Message::Board { board, wrote } => Ok((*board, wrote)),
            Message::Error { message } => Err(message),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_cases_board_is_read_and_new_works_and_notes_go_on_from_its_ids() {
        let mut w = world();
        let (seen, _) = asked(&mut w, Ask::Read).unwrap();
        assert_eq!((seen.name.as_str(), seen.goal.as_str(), seen.works.len(), seen.notes.len()), ("Сайт", "Сайт открывается за секунду", 1, 1));
        assert_eq!(seen.works[0].stand, Stand::Ready);
        let client = Plan { title: Some("клиент".into()), owns: Some(vec!["web".into()]), after: Some(vec!["w1".into()]), ..Plan::default() };
        let (seen, wrote) = asked(&mut w, Ask::Plan(PlanChange { item: Some(client), ..PlanChange::default() })).unwrap();
        assert_eq!((wrote.as_str(), seen.works[1].stand), ("w2", Stand::Planned), "after the case's w1");
        let note = nova_agent::board::view::NoteChange { kind: Kind::Contract, text: "дата — ISO 8601".into(), about: vec![], for_items: vec!["w2".into()] };
        assert_eq!(asked(&mut w, Ask::Note(note)).unwrap().1, "#2", "after the case's note");
        assert_eq!(asked(&mut w, Ask::Settle { id: 1, why: "учтено".into(), kept: None }).unwrap().0.notes.len(), 1);
        assert!(asked(&mut w, Ask::Plan(PlanChange::default())).unwrap_err().contains("nothing to write"));
        assert_eq!(w.board().unwrap().items.len(), 2, "a refused change writes nothing");
    }

    #[test]
    fn a_task_of_the_dispatcher_starts_a_work_with_its_goal_and_no_other_session_does() {
        let mut w = world();
        let (seen, wrote) = asked(&mut w, Ask::Start { item: "w1".into(), id: 5 }).unwrap();
        assert_eq!((wrote.as_str(), seen.works[0].stand, seen.works[0].item.session), ("w1", Stand::AtWork, Some(5)));
        assert_eq!(w.brief(5).unwrap().goal.as_ref().map(|g| g.goal.as_str()), Some("Описать API"), "the work's goal is the task's");
        assert!(asked(&mut w, Ask::Start { item: "w1".into(), id: 5 }).unwrap_err().contains("already does work"));
        assert!(asked(&mut w, Ask::Start { item: "w1".into(), id: 77 }).unwrap_err().contains("not a task of yours"));
        let system = World::new(&Setup::default(), "claude", None).unwrap();
        assert!(system.board().is_none());
        let mut system = system;
        assert!(asked(&mut system, Ask::Read).unwrap_err().contains("no board"));
    }
}
