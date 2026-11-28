// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's plan in its dispatcher's hands
//! (`docs/system-brain/project-board.md`): `plan` reads the board,
//! `plan_set` writes the project's goal and its works, `plan_note` writes
//! a note for the tasks, `settle_note` takes a dealt-with note off, and
//! `start_task`'s `item` gives a planned work to the task it starts.
//!
//! Only a project's dispatcher has them: the system's has no project, and
//! so no board. The board is told as a task's own `project` tells it
//! ([`crate::tools::board::said`]): one wording for both sides.

use super::Dispatch;
use crate::tools::{board::said, text, Tool};
use nova_agent::board::{
    stand::Stand,
    view::{Ask, PlanChange, View},
    Plan,
};
use serde_json::Value;

/// `start_task`'s `item`, for a project's dispatcher.
const ITEM: &str = "A planned work of your project's board, by id (w3), that this task does: the task is tied to it, \
    the work's goal becomes the task's goal in your ledger, and the task is told the board with its work in it. Plan the work \
    first (plan_set). A work whose task went to the archive with its goal open starts again the same way.";

impl Dispatch {
    /// The plan's tools: a project's dispatcher only.
    pub(super) fn plan_tools(&self) -> Vec<Value> {
        if self.project.is_none() {
            return Vec::new();
        }
        vec![
            Tool::new(
                "plan",
                "Your project's board: its goal, every work of the plan — who does it, where it stands, the files it owns, what it \
                 comes after, its branch and folder — the works that may start now, and the notes the tasks wrote (decisions, \
                 contracts, findings). Every task of the project reads the same board. Returns at once.",
            )
            .read_only()
            .json(),
            Tool::new(
                "plan_set",
                "Write your project's plan: its goal, a new work, a change to a work, or a work dropped. Work for more than one task \
                 is planned first: each work with the files it owns, so that no two open works write the same place, and the works \
                 it comes after. The plan is yours to decide and to change as the work goes; the tasks read it, and a task is given a \
                 work by start_task's item. What you leave out stays as it was. Returns at once.",
            )
            .optional("project_goal", "string", "What the whole project is for now: every work serves it.")
            .optional("item", "string", "Only to change a work that is on the board already: its id as plan tells it (w3). For a new work \
                leave it out: the board numbers the work and answers with its id.")
            .optional("title", "string", "The work's name in a few words; with no item it starts a new work.")
            .optional("goal", "string", "What this work is for: it becomes the goal of the task that does it.")
            .optional("done_when", "string", "What shows the work's goal is reached: something you can check.")
            .optional_strings("owns", "The folders and files this work writes, from the project's root (crates/api, docs/api.md).")
            .optional_strings("after", "The works that must be reached (or dropped) before this one starts, by the ids the board gave them — so plan \
                the works one call after another, never several at once; an empty list: none.")
            .optional("drop", "string", "A work to take off the plan, by id; say why.")
            .optional("why", "string", "Why the work is dropped.")
            .json(),
            Tool::new(
                "plan_note",
                "Write a note on your project's board for its tasks: a decision they must know, or a contract they rely on. The \
                 service tells it to the tasks doing the works it is for; every task reads it on the board. Returns at once.",
            )
            .arg("kind", "string", "decision: something settled. contract: what the works rely on (an API, a format). finding: what must be acted on.")
            .arg("text", "string", "The note, complete and self-contained, up to 600 characters.")
            .optional_strings("for", "The works it is for, by id (w3): the tasks doing them are told of it.")
            .optional_strings("about", "The files or folders it is about.")
            .json(),
            Tool::new(
                "settle_note",
                "Take a note off the board once it is dealt with: you decided on it, changed the plan by it, or wrote it down in the \
                 project's knowledge base. A note left standing is read by every task again and again. Returns at once.",
            )
            .arg("id", "integer", "The note's number, as the board names it (#7).")
            .optional("why", "string", "What became of it, in a few words.")
            .optional("kept", "string", "Where in the knowledge base it is written down now (a file's path), when it is.")
            .json(),
        ]
    }

    /// `start_task` with its `item`, for a project's dispatcher.
    pub(super) fn with_item(&self, start: Tool) -> Tool {
        match self.project {
            Some(_) => start.optional("item", "string", ITEM),
            None => start,
        }
    }

    /// The board of this dispatcher's project, asked `ask`.
    fn board(&self, ask: Ask) -> Result<(View, String), String> {
        if self.project.is_none() {
            return Err("only a project's dispatcher has a board; you have no project".into());
        }
        said::asked(&*self.service, ask)
    }

    /// `plan`: the whole board, and which works may start now.
    pub(super) fn plan(&self) -> Result<Vec<Value>, String> {
        let (view, _) = self.board(Ask::Read)?;
        let mut out = said::board(&view, self.me);
        let ready: Vec<&str> = view.works.iter().filter(|w| w.stand == Stand::Ready).map(|w| w.item.id.as_str()).collect();
        if !ready.is_empty() {
            out.push_str(&format!("\nMay start now: {} — start_task with item gives a work to a new task.", ready.join(", ")));
        }
        let gone: Vec<&str> = view.works.iter().filter(|w| w.item.unsettled()).map(|w| w.item.id.as_str()).collect();
        if !gone.is_empty() {
            out.push_str(&format!(
                "\nNeeds your decision: {} — its task went to the archive with its goal open. start_task with item starts it again; \
                 plan_set drop (with why) takes it off the plan. The works after it wait for that.",
                gone.join(", ")
            ));
        }
        Ok(vec![text(out)])
    }

    /// The plan's part of `project_status`: the board and its lines — the
    /// goal, every work where it stands, what may start. `None`: no plan
    /// is written (or the dispatcher has no board), and the status is the
    /// sessions' alone, as before the board.
    pub(super) fn plan_status(&self) -> Option<(View, Vec<String>)> {
        let (view, _) = self.board(Ask::Read).ok()?;
        if view.works.is_empty() && view.goal.is_empty() {
            return None;
        }
        let mut lines = vec![match view.goal.is_empty() {
            true => "The project's plan (its goal is not written yet):".to_string(),
            false => format!("The project's plan. Goal: {}", view.goal),
        }];
        lines.extend(view.works.iter().map(|w| format!("- {}", said::work(&view, w, self.me))));
        let ready: Vec<&str> = view.works.iter().filter(|w| w.stand == Stand::Ready).map(|w| w.item.id.as_str()).collect();
        if !ready.is_empty() {
            lines.push(format!("May start now, and no task does them yet: {}.", ready.join(", ")));
        }
        match view.notes.len() {
            0 => {}
            1 => lines.push("1 note stands on the board: plan reads it.".to_string()),
            n => lines.push(format!("{n} notes stand on the board: plan reads them.")),
        }
        Some((view, lines))
    }

    /// `plan_set`: the project's goal, a work new or changed, a work dropped.
    pub(super) fn plan_set(&self, args: &Value) -> Result<Vec<Value>, String> {
        let field = |key: &str| said::field(args, key);
        let (id, title, goal, done_when) = (field("item"), field("title"), field("goal"), field("done_when"));
        let (owns, after) = (said::list(args, "owns")?, said::list(args, "after")?);
        let named = title.is_some() || goal.is_some() || done_when.is_some() || owns.is_some() || after.is_some();
        let item = match (&id, named) {
            (None, false) => None,
            (None, true) if title.is_none() => return Err("a new work needs a title; to change a work, name it as item (w3)".into()),
            (Some(id), false) => return Err(format!("say what to change in work {id}: title, goal, done_when, owns or after")),
            _ => Some(Plan { id, title, goal, done_when, owns, after }),
        };
        let change = PlanChange { goal: field("project_goal"), item, drop: field("drop"), why: field("why").unwrap_or_default() };
        if change.is_empty() {
            return Err("nothing to write: name project_goal, a work (title, or item with what to change), or a work to drop".into());
        }
        let (planned, dropped, goal) = (change.item.is_some(), change.drop.clone(), change.goal.is_some());
        // 2026-11-19, the eval: a model planned three new works at once under ids of its own (w1, w2, w3) and lost a round to it.
        let (view, wrote) = self.board(Ask::Plan(change)).map_err(|err| match err.contains("no work ") {
            true => format!("{err}. A new work takes no item: leave it out and the board numbers it. Plan the works one call after \
                             another: after names only ids the board has given"),
            false => err,
        })?;
        let mut out = Vec::new();
        if goal {
            out.push(format!("The project's goal is written: {}", view.goal));
        }
        // The service names what it wrote: the work planned first, then the one dropped.
        if let Some(work) = wrote.split(", ").next().filter(|_| planned).and_then(|id| said::work_of(&view, id)) {
            out.push(format!("On the plan: {}", said::work(&view, work, self.me)));
            let twice = said::overlaps(&view, &work.item.id);
            if !twice.is_empty() {
                out.push(format!("Two writers of the same files: {}. Put one after the other (after) or give the place to one work.", twice.join("; ")));
            }
            if work.stand == Stand::Ready {
                out.push(format!("It may start now: start_task with item {}.", work.item.id));
            }
        }
        if let Some(id) = dropped {
            out.push(format!("Work {} is dropped; the works after it still wait for it: change their after if they go on.", id.trim()));
        }
        Ok(vec![text(out.join("\n"))])
    }

    /// `plan_note`: a note by the dispatcher.
    pub(super) fn plan_note(&self, args: &Value) -> Result<Vec<Value>, String> {
        let note = said::note_of(args)?;
        let (_, wrote) = self.board(Ask::Note(note.clone()))?;
        Ok(vec![text(said::noted(&wrote, &note, true))])
    }

    /// `settle_note`: any note of the project, with what became of it.
    pub(super) fn settle_note(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = said::note_id(args)?;
        let (why, kept) = (said::field(args, "why"), said::field(args, "kept"));
        if why.is_none() && kept.is_none() {
            return Err("say what became of the note (why), or where in the knowledge base it is written down (kept)".into());
        }
        let (view, _) = self.board(Ask::Settle { id, why: why.unwrap_or_default(), kept })?;
        let left = match view.notes.len() {
            0 => "no notes stand now".to_string(),
            n => format!("{n} still standing"),
        };
        Ok(vec![text(format!("Note #{id} is settled; {left}."))])
    }

    /// The canonical ID of the work named by `start_task`, found before the task is made —
    /// a task started for a work that cannot start would be left with
    /// nothing to do it for.
    pub(super) fn planned(&self, args: &Value) -> Result<Option<String>, String> {
        let Some(item) = said::field(args, "item") else { return Ok(None) };
        let (view, _) = self.board(Ask::Read)?;
        let Some(work) = said::work_of(&view, &item) else {
            return Err(format!("no work {item} on the board: plan lists the works, plan_set adds one"));
        };
        // «Gone» with no end written too: the board tells its dispatcher to start it again, and the service
        // frees it as it starts (`Board::release_gone`).
        if !work.item.planned() && !work.item.unsettled() && work.stand != Stand::Gone {
            return Err(format!("work {} is not waiting to start: {}", work.item.id, said::work(&view, work, self.me)));
        }
        Ok(Some(work.item.id.clone()))
    }

    /// Attach the task before its first message and apply any explicit goal override.
    pub(super) fn begin(&self, id: u64, item: &str, args: &Value) -> String {
        let view = match self.board(Ask::Start { item: item.into(), id }) {
            Ok((view, _)) => view,
            Err(err) => return format!(" It is not tied to work {item} of the plan ({err}).{}", self.first_goal(id, args)),
        };
        let mut out = format!(" It does work {item} of the plan.");
        if said::field(args, "goal").is_some() {
            out.push_str(&self.first_goal(id, args));
        }
        let Some(work) = said::work_of(&view, item) else { return out };
        let before = work.item.after.iter().filter_map(|a| said::work_of(&view, a));
        let early: Vec<&str> = before.filter(|b| b.stand.open()).map(|b| b.item.id.as_str()).collect();
        if !early.is_empty() {
            out.push_str(&format!(" It started before {} was reached or dropped, which the plan puts first.", early.join(", ")));
        }
        let twice = said::overlaps(&view, item);
        if !twice.is_empty() {
            out.push_str(&format!(" Two writers of the same files: {}.", twice.join("; ")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::board::said::tests::view;
    use crate::tools::dispatch::tests::{brief, info, said as told, Fake};
    use crate::tools::ToolSet;
    use nova_agent::board::{view::NoteChange, Kind};
    use nova_agent::wire::{Message, Request};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<Request>>>;

    /// Dispatcher 1 of project «Веб» ([`view`]: w1 at work by task 5, w2
    /// planned after it); a task it starts is 9.
    fn manager(project: bool) -> (Dispatch, Seen) {
        let seen = Seen::default();
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => Message::Sessions { sessions: vec![info(1, None), info(9, Some(1))], limits: vec![] },
                Request::CreateTask { .. } => Message::Created { id: 9 },
                Request::Brief { id: 9 } => {
                    let mut b = brief(9);
                    b.goal = Some(nova_agent::ledger::Goal { goal: "Страница из кэша".into(), ..Default::default() });
                    Message::Brief { brief: b }
                }
                Request::Board { ask: Ask::Plan(change), .. } if change.item.as_ref().is_some_and(|i| i.id.as_deref() == Some("w9")) => {
                    return Err("no work w9 on the board".into());
                }
                Request::Board { ask, .. } => {
                    let wrote = match ask {
                        Ask::Plan(change) => change.item.as_ref().map(|i| i.id.clone().unwrap_or("w2".into())).into_iter().chain(change.drop.clone()).collect::<Vec<_>>().join(", "),
                        Ask::Note(_) => "#2".into(),
                        Ask::Settle { id, .. } => format!("#{id}"),
                        _ => String::new(),
                    };
                    Message::Board { board: Box::new(view(Some(1))), wrote }
                }
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1));
        (d.with_project(project.then(|| "p1".to_string())), seen)
    }

    fn boards(seen: &Seen) -> Vec<Ask> {
        let seen = seen.lock().unwrap();
        seen.iter().filter_map(|r| if let Request::Board { ask, .. } = r { Some(ask.clone()) } else { None }).collect()
    }

    #[test]
    fn only_a_projects_dispatcher_has_the_plan() {
        let names = |d: &Dispatch| d.tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let (project, _) = manager(true);
        let (system, seen) = manager(false);
        for tool in ["plan", "plan_set", "plan_note", "settle_note"] {
            assert!(names(&project).iter().any(|n| n == tool) && !names(&system).iter().any(|n| n == tool), "{tool}");
        }
        let start = |d: &Dispatch| d.tools().into_iter().find(|t| t["name"] == "start_task").unwrap()["inputSchema"]["properties"]["item"].clone();
        assert!(start(&project).is_object() && start(&system).is_null(), "start_task's item is the plan's");
        assert!(told(system.call("plan", &json!({}))).contains("you have no project"));
        assert!(told(system.call("start_task", &json!({ "task": "x", "item": "w2" }))).contains("you have no project"));
        let asked = seen.lock().unwrap();
        assert!(!asked.iter().any(|r| matches!(r, Request::CreateTask { .. } | Request::Board { .. })), "no board is asked for, no task made");
    }

    #[test]
    fn plan_tells_the_board_and_what_may_start() {
        let (d, seen) = manager(true);
        let out = told(d.call("plan", &json!({})));
        assert!(out.starts_with("Project «Веб», its board") && out.contains("- w2 «клиент» — planned, waits for the works before it"), "{out}");
        assert!(!out.contains("May start now"), "w2 waits for w1: {out}");
        assert_eq!(boards(&seen), [Ask::Read]);
    }

    #[test]
    fn the_plan_is_told_for_the_projects_status_and_the_systems_dispatcher_has_none() {
        let (d, _) = manager(true);
        let (view, lines) = d.plan_status().expect("a plan is written");
        assert_eq!((view.works.len(), lines.len()), (2, 4), "{lines:?}");
        assert_eq!(lines[0], "The project's plan. Goal: Сайт открывается за секунду");
        assert!(lines[1].starts_with("- w1 «контракт» — task 5, at work") && lines[2].starts_with("- w2 «клиент» — planned"), "{lines:?}");
        assert_eq!(lines[3], "1 note stands on the board: plan reads it.");
        assert!(manager(false).0.plan_status().is_none());
    }

    #[test]
    fn plan_set_writes_the_goal_a_work_and_a_drop_and_names_two_writers() {
        let (d, seen) = manager(true);
        let out = told(d.call("plan_set", &json!({ "title": " клиент ", "goal": "Страница из кэша", "owns": ["web", "crates/api/src/types"], "after": "w1" })));
        assert!(out.starts_with("On the plan: w2 «клиент» — planned") && out.contains("Two writers of the same files: w1 (task 5) also owns crates/api."), "{out}");
        let list = |l: &[&str]| Some(l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let item = Plan { title: Some("клиент".into()), goal: Some("Страница из кэша".into()), owns: list(&["web", "crates/api/src/types"]), after: list(&["w1"]), ..Plan::default() };
        assert_eq!(boards(&seen), [Ask::Plan(PlanChange { item: Some(item), ..PlanChange::default() })]);

        let out = told(d.call("plan_set", &json!({ "project_goal": "Быстрый сайт", "item": "w1", "after": [], "drop": "w2", "why": "не нужно" })));
        assert!(out.contains("The project's goal is written") && out.contains("On the plan: w1 «контракт»") && out.contains("Work w2 is dropped"), "{out}");
        let change = PlanChange {
            goal: Some("Быстрый сайт".into()),
            item: Some(Plan { id: Some("w1".into()), after: Some(vec![]), ..Plan::default() }),
            drop: Some("w2".into()),
            why: "не нужно".into(),
        };
        assert_eq!(boards(&seen).last(), Some(&Ask::Plan(change)), "an empty after is said: nothing comes before it now");

        assert!(told(d.call("plan_set", &json!({}))).contains("nothing to write"));
        assert!(told(d.call("plan_set", &json!({ "goal": "x" }))).contains("a new work needs a title"));
        assert!(told(d.call("plan_set", &json!({ "item": "w1" }))).contains("say what to change in work w1"));
        assert_eq!(boards(&seen).len(), 2, "a call that names nothing asks nothing");
        let invented = told(d.call("plan_set", &json!({ "item": "w9", "title": "замер" })));
        assert!(invented.starts_with("error: no work w9 on the board. A new work takes no item") && invented.contains("one call after another"), "{invented}");
    }

    #[test]
    fn it_writes_notes_for_the_tasks_and_settles_any_with_what_became_of_it() {
        let (d, seen) = manager(true);
        let out = told(d.call("plan_note", &json!({ "kind": "contract", "text": "ответ — JSON", "for": ["w2"] })));
        assert_eq!(out, "Note #2 (contract) is on the board. The tasks doing w2 are told of it by the service.");
        let note = NoteChange { kind: Kind::Contract, text: "ответ — JSON".into(), about: vec![], for_items: vec!["w2".into()] };
        assert_eq!(boards(&seen), [Ask::Note(note)]);
        assert!(told(d.call("settle_note", &json!({ "id": 1 }))).contains("say what became of the note"));
        assert_eq!(told(d.call("settle_note", &json!({ "id": "#1", "kept": "docs/api.md" }))), "Note #1 is settled; 1 still standing.");
        assert_eq!(boards(&seen).last(), Some(&Ask::Settle { id: 1, why: String::new(), kept: Some("docs/api.md".into()) }));
    }

    #[test]
    fn a_task_started_with_an_item_is_tied_to_the_work_before_it_is_told() {
        let (d, seen) = manager(true);
        let out = told(d.call("start_task", &json!({ "task": "сделай клиент", "item": "W2" })));
        assert!(out.starts_with("Started task 9") && out.contains("It does work w2 of the plan."), "{out}");
        assert!(out.contains("Its goal is in your ledger.") && out.contains("It started before w1 was reached"), "{out}");
        assert!(out.contains("Two writers of the same files: w1 (task 5) also owns crates/api."), "{out}");
        let order: Vec<&str> = seen
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| match r {
                Request::Board { ask: Ask::Read, .. } => Some("read"),
                Request::CreateTask { .. } => Some("create"),
                Request::Board { ask: Ask::Start { item, id: 9 }, .. } if item == "w2" => Some("start"),
                Request::Say { .. } => Some("say"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["read", "create", "start", "say"], "the board is told ahead of its first word with its work in it");

        let before = seen.lock().unwrap().len();
        assert!(told(d.call("start_task", &json!({ "task": "x", "item": "w1" }))).contains("work w1 is not waiting to start"));
        assert!(told(d.call("start_task", &json!({ "task": "x", "item": "w7" }))).contains("no work w7 on the board"));
        assert!(!seen.lock().unwrap()[before..].iter().any(|r| matches!(r, Request::CreateTask { .. })), "no task is made for a work that cannot start");
    }

    // #2249: a work «gone» with no end written (its task's number stands, the service holds no such session). The
    // board's words tell the dispatcher to start it again with a new task; the tool refused before asking the service.
    #[test]
    fn a_work_whose_task_is_gone_with_no_end_written_is_started_again_by_start_task() {
        use nova_agent::board::{digest::Reader, view::View, Author, Board as Kept, Plan};
        let seen = Seen::default();
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => Message::Sessions { sessions: vec![info(1, None), info(9, Some(1))], limits: vec![] },
                Request::CreateTask { .. } => Message::Created { id: 9 },
                Request::Brief { id: 9 } => {
                    let mut b = brief(9);
                    b.goal = Some(nova_agent::ledger::Goal { goal: "кэш".into(), ..Default::default() });
                    Message::Brief { brief: b }
                }
                Request::Board { ask, .. } => {
                    let mut b = Kept::of("p1");
                    b.plan(Plan { title: Some("кэш".into()), goal: Some("Кэш".into()), ..Plan::default() }, Author::default(), 1).unwrap();
                    b.start("w1", 7).unwrap();
                    // The service holds no session 7; asked to start, it frees the work and ties it to the new task.
                    let started = matches!(ask, Ask::Start { .. });
                    if started {
                        assert!(b.release_gone(&|_| None, 2));
                        b.start("w1", 9).unwrap();
                    }
                    let facts = |s: u64| (started && s == 9).then_some(nova_agent::board::stand::Facts::default());
                    let view = View::of(&b, "Веб", Reader { session: Some(1), profile: None }, &facts, &|_| None);
                    assert_eq!(view.works[0].stand == Stand::Gone, !started);
                    Message::Board { board: Box::new(view), wrote: String::new() }
                }
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1)).with_project(Some("p1".to_string()));
        let out = told(d.call("start_task", &json!({ "task": "сделай кэш снова", "item": "w1" })));
        assert!(out.starts_with("Started task 9") && out.contains("It does work w1 of the plan."), "{out}");
        assert!(out.contains("Its goal is in your ledger.") && !out.contains("note_goal"), "{out}");
        let asked = seen.lock().unwrap();
        assert!(asked.iter().any(|r| matches!(r, Request::Board { ask: Ask::Start { item, id: 9 }, .. } if item == "w1")), "the service is asked to start it");
    }
}
