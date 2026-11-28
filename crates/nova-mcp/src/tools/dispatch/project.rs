// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `tasks` of a project's dispatcher: every open session of its project,
//! not only the tasks it started — the user's chats in the project («Новая
//! задача в проекте»), their subtasks and chats working in its folders.
//! The service cuts its list to the project (`nova-agentd`'s `hub/scope`),
//! so whatever the list holds besides the dispatcher is the project's;
//! here they are only sorted into its own tasks and the rest, and the rest
//! is said with what the dispatcher may do with them (read, tell, archive).

use super::{runner, state, task_line, Dispatch};
use nova_agent::wire::SessionInfo;

/// The most of the project's other sessions told: a list read in one
/// breath; the rest are named by count, and `project_status` lists all.
const MOST: usize = 40;

/// How far up a chain of parents is followed (subtasks nest a few levels).
const DEPTH: usize = 8;

/// Whether session `id` in `sessions` is a task of dispatcher `me`, or a
/// subtask of one.
pub(super) fn own(sessions: &[SessionInfo], id: u64, me: Option<u64>) -> bool {
    let Some(me) = me else { return false };
    let mut at = id;
    for _ in 0..DEPTH {
        match sessions.iter().find(|s| s.id == at).and_then(|s| s.parent) {
            Some(p) if p == me => return true,
            Some(p) => at = p,
            None => return false,
        }
    }
    false
}

impl Dispatch {
    /// `start_task`'s `profile`, as this dispatcher may use it: a project's
    /// runs its tasks on the project's tasks role and names a server only
    /// when the user asked (`nova-agentd`'s `hub/asked_server`).
    pub(super) fn profile_said(&self) -> String {
        match self.project {
            Some(_) => format!(
                "Only when the user asked for one in this conversation or the project's tasks role names it: {}. \
                 Left out: follow the project's tasks role for the selected CLI.",
                self.runners_said()
            ),
            None => format!("Where the task runs: {}. Left out: where you run.", self.runners_said()),
        }
    }

    /// Task `id` asked for on model server `asked`, when the service put it
    /// elsewhere: what to add to `start_task`'s answer. A project's task
    /// runs on a server only when its tasks role names it or the user
    /// asked for it (`nova-agentd`'s `hub/asked_server`).
    pub(super) fn not_on(&self, id: u64, asked: Option<&str>) -> Result<String, String> {
        let Some(asked) = asked else { return Ok(String::new()) };
        let Some(info) = self.sessions()?.into_iter().find(|s| s.id == id) else { return Ok(String::new()) };
        if info.profile.as_deref() == Some(asked) {
            return Ok(String::new());
        }
        Ok(format!(
            ", {}: «{asked}» was skipped. A project's task goes to a model server only when the role names \
             it or the user asked for it",
            runner(&info)
        ))
    }

    /// The lines of `tasks` for a project's dispatcher, out of its list `sessions`.
    pub(super) fn project_tasks(&self, sessions: &[SessionInfo]) -> Vec<String> {
        let line = |s: &SessionInfo| match self.brief(s.id) {
            Ok(b) => task_line(&b, Some(s)),
            // A chat on another model server keeps its words there: its state and where it runs only.
            Err(_) => format!("{} — {}, {}, in {}", s.id, state(s.state), runner(s), s.cwd),
        };
        let others = sessions.iter().filter(|s| Some(s.id) != self.me);
        let (mine, rest): (Vec<&SessionInfo>, Vec<&SessionInfo>) = others.partition(|s| own(sessions, s.id, self.me));
        let mut lines: Vec<String> = mine.iter().map(|s| line(s)).collect();
        if lines.is_empty() {
            lines.push("No tasks of yours.".into());
        }
        if !rest.is_empty() {
            lines.push(String::new());
            lines.push(
                "The rest of this project's work, which you did not start (the user's chats in the project, their subtasks, chats in its \
                 folders). They are the project's tasks too: read them with task_status, tell them with tell_task, archive finished ones \
                 with tidy_project. Answering their permissions, stopping them and their schedules are the user's:"
                    .into(),
            );
            lines.extend(rest.iter().take(MOST).map(|s| line(s)));
            if rest.len() > MOST {
                lines.push(format!("…and {} more: project_status lists them all.", rest.len() - MOST));
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::tests::{info, said, world};
    use crate::tools::ToolSet;
    use serde_json::json;

    #[test]
    fn its_own_tasks_and_their_subtasks_are_its() {
        let list = [info(1, None), info(2, Some(1)), info(3, Some(2)), info(4, None), info(5, Some(4))];
        let mine: Vec<u64> = list.iter().map(|s| s.id).filter(|id| own(&list, *id, Some(1))).collect();
        assert_eq!(mine, [2, 3]);
        assert!(!own(&list, 2, None), "the tools of nobody");
        let looped = [info(1, Some(2)), info(2, Some(1))];
        assert!(!own(&looped, 1, Some(9)), "a loop of parents ends");
    }

    #[test]
    fn a_projects_dispatcher_lists_the_users_work_in_the_project_too() {
        let (d, _) = world(vec![]);
        let d = d.with_project(Some("p1".into()));
        // The service's list for it: itself (1), its tasks (5, 6) and the user's chat in the project (7).
        let text = said(d.call("tasks", &json!({})));
        let (own, rest) = text.split_once("The rest of this project's work").expect(&text);
        assert!(own.contains("5 «") && own.contains("6 «") && !own.contains("7 «"), "{text}");
        assert!(rest.contains("7 «") && rest.contains("tell_task") && rest.contains("tidy_project"), "{text}");
        assert!(!text.contains("not your tasks"), "not the system's «the user's own chats»: {text}");
    }

    #[test]
    fn a_task_the_service_put_on_the_tasks_role_says_so() {
        use crate::tools::dispatch::tests::Fake;
        use nova_agent::wire::{Message, Request, Role};
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => {
                    let mut me = info(1, None);
                    (me.role, me.project) = (Role::Dispatcher, Some("p1".into()));
                    Message::Sessions { sessions: vec![me, info(9, Some(1))], limits: vec![] }
                }
                Request::CreateTask { .. } => Message::Created { id: 9 },
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(reply) }), Some(1)).with_project(Some("p1".into()));
        assert_eq!(d.not_on(9, None), Ok(String::new()), "no server asked");
        let said = d.not_on(9, Some("Local agent")).unwrap();
        assert!(said.contains("on the Codex subscription: «Local agent» was skipped"), "{said}");
        let about = d.tools().into_iter().find(|t| t["name"] == "start_task").unwrap().to_string();
        assert!(about.contains("Only when the user asked for one"), "{about}");
    }

    /// Ревью-2: у Диспетчера системы подзадача его задачи — его работа
    /// (служба пускает его сказать ей, ответить и остановить), а `tasks`
    /// кладёт её к «не вашим» и зовёт «задачей другого диспетчера».
    #[test]
    fn review2_a_subtask_of_its_own_task_is_listed_as_its_own() {
        use crate::tools::dispatch::tests::Fake;
        use nova_agent::wire::{Message, Request, Role};
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::List => {
                    let mut me = info(1, None);
                    me.role = Role::Dispatcher;
                    Message::Sessions { sessions: vec![me, info(5, Some(1)), info(8, Some(5))], limits: vec![] }
                }
                Request::Brief { id } => Message::Brief { brief: crate::tools::dispatch::tests::brief(*id) },
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(reply) }), Some(1));
        let text = said(d.call("tasks", &json!({})));
        assert!(!text.contains("a task of another dispatcher"), "its own task's subtask is called another dispatcher's: {text}");
        assert!(!text.contains("not yours"), "its own work is said to be not its: {text}");
    }
}
