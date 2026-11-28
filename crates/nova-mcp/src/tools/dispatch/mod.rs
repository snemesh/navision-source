// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's tools: background tasks in nova-agentd.
//!
//! The dispatcher (the voice of NovaOS) talks and delegates: each task is
//! an ordinary System Brain session that names the dispatcher as its
//! parent, so nova-agentd tells the dispatcher how it goes. Every tool
//! returns at once — starting a task sends it and leaves — so the
//! conversation never waits for the work. The tools reach the service
//! through [`Service`] ([`Socket`] for real).

mod archive;
mod asked;
mod ask_archive;
mod autopilot;
mod chats;
mod decisions;
mod instructions;
mod ledger;
mod ledger_actions;
mod logins;
mod offer;
mod others;
mod plan;
mod project;
mod repeat;
mod said;
mod service;
mod settings;
mod settle_item;
mod status;
mod tell;
mod tidy;
mod user_desk;
mod who;

pub use service::{Failure, Service, Socket};
pub(crate) use service::Ask;
pub(super) use asked::{answers, task_of};
pub(super) use said::{local_clock, runner, state, status, task_line};

use super::{project_summary, text, About, Args, Tool, ToolSet};
use nova_agent::{
    accounts::{Account, Accounts},
    profiles::{Profile, Profiles},
    words,
    wire::{self, Message, Request, SessionInfo, TaskAgent, TaskLogin},
    Brief, Decision,
};
use serde_json::Value;

/// `nova-dispatch`.
pub const ABOUT: About = About {
    name: "dispatch",
    title: "NovaOS dispatcher",
    instructions: "Background tasks of NovaOS's assistant. start_task hands work to a full agent that runs on its own; \
        every tool returns at once and the conversation goes on. Progress arrives by itself in task-update \
        messages. project_summary tells how the work stands, task_status the details of one task. A task's permission request or question is the user's \
        to answer on its card; answer_task answers it only while the user has your autopilot on. \
        A task can repeat on a schedule in its own chat (repeat_task). \
        You archive tasks yourself: close_task (and tidy_project) put them on a card in your chat and answer it at once — \
        only what the user asked to close, or work that is done and checked. \
        Any chat in tasks — the user's own, another dispatcher's task — is read with chat_status; \
        close_chat archives one when the user asked you to tidy up, and only if the service finds its work done. An archived task \
        comes back with reopen_task; archived_tasks lists them. \
        Every task has a goal in your ledger (ledger, note_goal): give it at start_task, judge results against it, and mark it \
        reached or dropped instead of giving the task more rounds.",
};

/// `start_task`'s `profile` for the CLI's own subscription, whatever the
/// dispatcher runs on.
const SUBSCRIPTION: &str = "subscription";

/// The dispatcher's tools, for dispatcher `me` (its session id).
pub struct Dispatch {
    service: Box<dyn Service>,
    me: Option<u64>,
    /// The user's LLM profiles: where a task may run besides the
    /// subscription (a local model, `Runner`).
    profiles: Profiles,
    /// The CLIs' subscriptions of the user's own: a task runs on one the
    /// user names ([`logins`]).
    logins: Accounts,
    /// The dispatcher's project, if it is a project's: it tidies the
    /// project's finished tasks ([`tidy`]).
    project: Option<String>,
    /// The user turned its autopilot on: its decisions are its own ([`autopilot`]).
    autopilot: bool,
    /// What its tasks may run on: the CLIs, their models and efforts, Settings' choice ([`offer`]).
    offer: Box<dyn offer::Offer>,
    input: super::turn_input::Delivery,
}

impl Dispatch {
    pub fn new(service: Box<dyn Service>, me: Option<u64>) -> Self {
        Self { service, me, profiles: Profiles::user(), logins: Accounts::user(), project: None, autopilot: false,
            offer: Box::new(offer::Live), input: Default::default() }
    }

    /// The same, with the profiles of `profiles` (tests).
    pub fn with_profiles(self, profiles: Profiles) -> Self {
        Self { profiles, ..self }
    }

    /// The same, as the dispatcher of project `project`.
    pub fn with_project(self, project: Option<String>) -> Self {
        Self { project, ..self }
    }

    /// The same, with the subscriptions of `logins` (tests).
    #[cfg(test)]
    pub(crate) fn with_logins(self, logins: Accounts) -> Self {
        Self { logins, ..self }
    }

    /// The same, reading what tasks may run on from `offer` (tests).
    #[cfg(test)]
    pub(crate) fn with_offer(self, offer: Box<dyn offer::Offer>) -> Self {
        Self { offer, ..self }
    }

    /// The user's subscriptions; none when the file cannot be read.
    fn subscriptions(&self) -> Vec<Account> {
        self.logins.list().unwrap_or_default()
    }

    /// The user's profiles; none when the file cannot be read.
    fn runners(&self) -> Vec<Profile> {
        self.profiles.list().unwrap_or_default()
    }

    /// The service and the dispatcher nova-agentd started this with
    /// ([`wire::SOCKET_VAR`], [`wire::DISPATCHER_VAR`]), and its project
    /// ([`wire::PROJECT_VAR`]).
    pub fn from_env() -> Self {
        let me = std::env::var(wire::DISPATCHER_VAR).ok().and_then(|v| v.trim().parse().ok());
        let project = std::env::var(wire::PROJECT_VAR).ok().map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        let autopilot = std::env::var(nova_agent::autopilot::VAR).is_ok_and(|v| v.trim() == "1");
        Self::new(Box::new(Socket(wire::socket_path())), me).with_project(project).with_autopilot(autopilot)
    }

    /// Ask the service for the reply `pick` takes ([`Ask::reply`]).
    fn reply<T>(&self, req: Request, pick: impl FnOnce(Message) -> Result<T, Box<Message>>) -> Result<T, String> {
        Ok(self.service.reply(req, pick)?)
    }

    /// Ask the service for what it answers with a plain `Ok` ([`Ask::done`]).
    fn done(&self, req: Request) -> Result<(), String> {
        Ok(self.service.done(req)?)
    }

    fn sessions(&self) -> Result<Vec<SessionInfo>, String> {
        self.reply(Request::List, |m| match m {
            Message::Sessions { sessions, .. } => Ok(sessions),
            other => Err(Box::new(other)),
        })
    }

    fn brief(&self, id: u64) -> Result<Brief, String> {
        self.reply(Request::Brief { id }, |m| match m {
            Message::Brief { brief } => Ok(brief),
            other => Err(Box::new(other)),
        })
    }

    /// The task named by the call's `id`: never the dispatcher itself. A
    /// fast model often sends the number as text ("2"): taken too.
    fn task(&self, args: &Value) -> Result<u64, String> {
        let id = match args["id"].as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok()) {
            Some(id) => id,
            None => Args(args).int("id")?,
        };
        if Some(id) == self.me {
            return Err("that is you, the dispatcher, not a task".into());
        }
        Ok(id)
    }

    fn start_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        if args.get("request_turn").is_some() {
            if ["task", "prompt", "description"].iter().any(|k| args.get(k).is_some()) {
                return Err("choose request_turn for the whole request or task for a composed brief".into());
            }
            return self.input.send(self.service.as_ref(), args, |task| self.start(args, task));
        }
        self.start(args, task_of(args)?)
    }

    fn start(&self, args: &Value, task: String) -> Result<Vec<Value>, String> {
        // The planned work it will do, found on the board before the task is made ([`plan`]).
        let item = self.planned(args)?;
        let parent = self.me.ok_or("no dispatcher session")?;
        let me = self.sessions()?.into_iter().find(|s| s.id == parent).ok_or("no dispatcher session")?;
        // Where it runs: a profile named (`Some(Some)`), the subscription
        // named (`Some(None)`), or as the dispatcher runs (`None`).
        let runner = match args["profile"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
            None => None,
            Some(p) if p.eq_ignore_ascii_case(SUBSCRIPTION) => Some(None),
            Some(name) => match self.runners().into_iter().find(|r| r.named(name)) {
                Some(found) => Some(Some(found)),
                None => return Err(format!("no profile «{name}»: {}", self.runners_said())),
            },
        };
        let named = match args["provider"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
            None => None,
            Some(id) => match nova_agent::providers::find(id) {
                Some(adapter) => Some(adapter.id()),
                None => return Err(format!("provider must be one of {}, not {id}", nova_agent::providers::ids())),
            },
        };
        let asked_server = runner.as_ref().and_then(|r| r.as_ref()).map(|p| p.name.clone());
        // A login named: its CLI, on no server.
        let login = self.login_of(args, asked_server.as_deref(), named)?;
        let named = named.or(login.as_ref().and_then(|l| l.provider));
        let runner = if login.is_some() { Some(None) } else { runner };
        // A profile's API decides its CLI.
        let provider = match (&runner, named) {
            (Some(Some(p)), Some(named)) if named != p.kind.provider() => {
                return Err(format!("profile «{}» runs on {}, not {named}", p.name, p.kind.provider()));
            }
            (Some(Some(p)), _) => p.kind.provider(),
            (_, Some(named)) => named,
            (_, None) => self.project.as_deref().and_then(|p| self.offer.project_role(p)).map_or(me.provider, |r| r.provider),
        };
        let cwd = match args["cwd"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
            Some(cwd) => nova_paths::xdg::expand_tilde(cwd),
            None => me.cwd.into(),
        };
        let model = args["model"].as_str().map(str::trim).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("default")).map(String::from);
        // Not on a server of the user's: another server may not know it.
        let effort = match runner { Some(Some(_)) => None, _ => self.effort_of(args, provider, model.as_deref())? };
        let selected_login = match &login {
            Some(login) => Some(login.id.map_or(TaskLogin::Own, TaskLogin::Account)),
            None if matches!(runner, Some(None)) => Some(TaskLogin::Main),
            None => None,
        };
        let cwd = cwd.to_string_lossy().into_owned();
        let agent = TaskAgent { provider: named, profile: asked_server.clone(), login: selected_login, model };
        let create = Request::CreateTask { parent, cwd: cwd.clone(), autonomy: me.autonomy, agent };
        let id = self.reply(create, |m| match m {
            Message::Created { id } => Ok(id),
            other => Err(Box::new(other)),
        })?;
        let account = login.map_or_else(String::new, |l| format!(" on {}", l.name));
        let account = account + &self.set_task_effort(id, effort)? + &self.not_on(id, asked_server.as_deref())?;
        // Tied to its work before its first word: the board it is told then names the work as its own.
        let mut goal = match &item {
            Some(item) => self.begin(id, item, args),
            None => self.first_goal(id, args),
        };
        self.done(Request::say(id, task)).map_err(|e| format!("Task {id} was created; check its state before retrying the initial message: {e}"))?;
        let brief = self.brief(id).ok();
        if item.is_some() && super::board::said::field(args, "goal").is_none()
            && brief.as_ref().and_then(|b| b.goal.as_ref()).is_some_and(|g| !g.goal.is_empty()) {
            goal.push_str(" Its goal is in your ledger.");
        }
        let title = brief.as_ref().map(|b| b.title.clone()).unwrap_or_default();
        if brief.is_some_and(|b| b.queued) {
            return Ok(vec![text(format!(
                "Task {id} «{title}» waits in the queue{account}: its model server works on another task now. \
                 It starts by itself when the server is free; its progress will come as «{}» messages.{goal}",
                words::updates()
            ))]);
        }
        Ok(vec![text(format!(
            "Started task {id} «{title}» in {cwd}{account}. It works in the background; its progress will come as «{}» messages.{goal}",
            words::updates()
        ))])
    }

    /// The profiles a task may run on, for the tool's description and errors.
    fn runners_said(&self) -> String {
        let mut said: Vec<String> = self
            .runners()
            .iter()
            .map(|p| {
                let slots = match p.runner.slots {
                    Some(1) => ", one task at a time (more wait in a queue)".to_string(),
                    Some(n) => format!(", {n} tasks at a time (more wait in a queue)"),
                    None => String::new(),
                };
                let about = if p.runner.about.is_empty() { String::new() } else { format!(": {}", p.runner.about) };
                format!("«{}» (the user's own model server{slots}){about}", p.name)
            })
            .collect();
        said.push(format!("«{SUBSCRIPTION}» (the CLI's subscription)"));
        said.join("; ")
    }

    fn tasks(&self, args: &Value) -> Result<Vec<Value>, String> {
        let all = args["all"].as_bool().unwrap_or(false) || args["all"].as_str().is_some_and(|s| s.trim() == "true");
        let sessions = self.sessions()?;
        // A project's dispatcher looks after its whole project ([`project`]).
        if self.project.is_some() {
            return Ok(vec![text(self.project_tasks(&sessions).join("\n"))]);
        }
        // Its tasks and their subtasks at any depth: the service lets it tell, answer and stop them all.
        let mine: Vec<&SessionInfo> = sessions.iter().filter(|s| s.parent.is_some() && (self.me.is_none() || project::own(&sessions, s.id, self.me))).collect();
        let mut lines: Vec<String> = mine
            .iter()
            .map(|s| match self.brief(s.id) {
                Ok(b) => task_line(&b, Some(s)),
                Err(err) => format!("{} «{}» — {} ({err})", s.id, s.title, state(s.state)),
            })
            .collect();
        if lines.is_empty() {
            lines.push("No tasks.".into());
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        if let Some(others) = others::said(&sessions, self.me, now, all) {
            lines.push(String::new());
            lines.push(others);
        }
        Ok(vec![text(lines.join("\n"))])
    }

    fn task_status(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        if !args["seq"].is_null() {
            return project_summary::evidence(self.service.as_ref(), self.me, id, args);
        }
        let sessions = self.sessions()?;
        // Not its task: the user's chat or another dispatcher's, said as one (told «Task 7», the voice called it its task).
        if sessions.iter().any(|s| s.id == id) && !project::own(&sessions, id, self.me) {
            return self.chat_status(args);
        }
        let b = self.brief(id)?;
        let info = sessions.into_iter().find(|s| s.id == id);
        Ok(vec![text(status(&b, info.as_ref()))])
    }

    fn tell_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let message = Args(args).text("text")?;
        self.done(Request::say(id, message))?;
        Ok(vec![text(format!("Told task {id}."))])
    }

    fn answer_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let answers = answers(&args["answer"]);
        let decision = match (Args(args).text("decision"), &answers) {
            (_, Some(_)) => None,
            (Ok(d), None) => Some(match d.as_str() {
                "allow" => Decision::Allow,
                "allow_session" => Decision::AllowSession,
                "deny" => Decision::Deny,
                other => return Err(format!("decision must be allow, allow_session or deny, not {other}")),
            }),
            (Err(e), None) => return Err(format!("{e}; or give answer for a question")),
        };
        let approval = match args["approval"].as_str().filter(|a| !a.is_empty()) {
            Some(a) => a.to_string(),
            None => {
                let pending = self.brief(id)?.pending;
                match pending.as_slice() {
                    [] => return Err(format!("task {id} waits for no permission")),
                    [one] => one.id.clone(),
                    many => return Err(format!("task {id} waits for several: {}; name one as approval", many.iter().map(|w| format!("{} ({})", w.id, w.what)).collect::<Vec<_>>().join(", "))),
                }
            }
        };
        let said = match (decision, answers) {
            (_, Some(answers)) => {
                let said = format!("answered «{}»", answers.join(" / "));
                self.done(Request::Reply { id, approval, answers })?;
                said
            }
            (Some(decision), None) => {
                self.done(Request::Answer { id, approval, decision })?;
                match decision {
                    Decision::Allow => "allowed".into(),
                    Decision::AllowSession => "allowed for the rest of the task".into(),
                    Decision::Deny => "denied".into(),
                }
            }
            (None, None) => unreachable!("a decision or answers"),
        };
        Ok(vec![text(format!("Task {id}: {said}."))])
    }

    fn stop_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        self.done(Request::Interrupt { id })?;
        Ok(vec![text(format!("Task {id} is stopped; it keeps its conversation and goes on when told."))])
    }


    /// A round over the tasks in `minutes` (0: none until they have news).
    fn check_back(&self, args: &Value) -> Result<Vec<Value>, String> {
        let Some(id) = self.me else { return Err("there is no dispatcher to come back to".into()) };
        let minutes = match &args["minutes"] {
            Value::String(s) => s.trim().parse().map_err(|_| format!("minutes must be a whole number, not {s}"))?,
            _ => Args(args).int("minutes")?,
        };
        let minutes = u32::try_from(minutes).map_err(|_| "minutes must be from 0 to 240".to_string())?;
        let reason = args["reason"].as_str().map(str::trim).unwrap_or_default().to_string();
        self.done(Request::CheckBack { id, minutes, reason })?;
        Ok(vec![text(match minutes {
            0 => "No round until a task has news — but work that rests with its goal open has no news to come: while it does, \
                  rounds still come by themselves, in 30 min and twice as long after each one with no news, up to 4 h, until \
                  you settle its goal (note_goal) or give it its next step."
                .to_string(),
            m => {
                let (round, updates) = (words::round(), words::updates());
                format!("A round over your tasks comes in {} min as a «{round}» line of «{updates}».", m.clamp(1, 240))
            }
        })])
    }
}

impl ToolSet for Dispatch {
    fn tools(&self) -> Vec<Value> {
        let id = "The task's id (from start_task or tasks).";
        vec![
            self.with_item(Tool::new("start_task", format!("Hand work to a background task: a full NovaOS assistant (a strong model with the user's tools and permissions) starts on it at once and works on its own. Returns immediately with the task's id and title; the conversation goes on while it works, and its progress comes as «{}» messages. Describe the task completely: its agent does not hear this conversation. For work the user wants again and again (every hour, every morning), call repeat_task with its id next.", words::updates()))
                .optional("task", "string", "A complete composed brief, e.g. for part of the work, a retry, or added context. Use task or request_turn.")
                .optional("request_turn", "integer", "Copy the current user's whole request verbatim using its NovaOS request_turn number.")
                .optional("cwd", "string", "Folder to work in (absolute or ~/…); the dispatcher's folder if left out.")
                .optional("provider", "string", &format!(
                    "The agent CLI: {}; left out, the CLI of the named account or profile, then the tasks role, then the dispatcher's CLI.",
                    nova_agent::providers::ids()
                ))
                .optional("account", "string", &format!(
                    "The login the task runs on: a subscription by name or number — {} — or «{}» for the user's own login of the CLI. \
                     Left out: the CLI's main one (a project's: its tasks role's). task_agents lists them.",
                    logins::said(&self.subscriptions()), offer::OWN
                ))
                .optional("model", "string", "A model of that CLI (task_agents lists them). Left out: what Settings choose for tasks, else the CLI's default.")
                .optional("effort", "string", "How hard the model thinks: one of the efforts task_agents lists for that model. \
                    Left out: what Settings choose for tasks.")
                .optional("profile", "string", &self.profile_said())
                .optional("goal", "string", "What the work is for, in your words: written in your ledger, the result is judged by it.")
                .optional("done_when", "string", "What shows the goal is reached: something you can check."))
                .json(),
            Tool::new("task_agents", "What a task can run on: each installed agent CLI with its subscriptions (the user's own login and \
                the ones added in Settings, by name and number), the models it offers with the efforts each takes, and what Settings \
                choose for tasks when start_task names nothing. For start_task's and move_task's provider, account, model and effort. \
                It may start the CLIs for a moment to list their models.")
                .read_only()
                .json(),
            Tool::new("move_task", "Change who does one of your tasks from its next turn: its subscription, CLI, model or effort. Only for \
                a task not at work (its turn over, asleep, stopped): one at work or waiting for an answer is refused. On the same CLI its \
                conversation goes on whole; another CLI is handed the chat and says what it loses. «default» sets a model or effort \
                back to what Settings choose. Returns at once.")
                .arg("id", "integer", id)
                .optional("account", "string", &format!("A subscription by name or number, or «{}» for the user's own login of the CLI.", offer::OWN))
                .optional("provider", "string", "Another agent CLI; left out, the one of the account named, else the task's own.")
                .optional("model", "string", "A model of that CLI, or «default».")
                .optional("effort", "string", "An effort the model takes, or «default».")
                .json(),
            Tool::new("tasks", "Your tasks now: id, title, state (working, waiting for permission, idle, asleep), plan progress and the latest notable event of each; then the user's own recent chats and other dispatchers' tasks, which are not yours (chat_status reads one). Returns at once.")
                .optional("all", "boolean", "true: every chat the user keeps open, old finished ones too — to sort them out and close what is done.")
                .read_only()
                .json(),
            project_summary::tool(),
            project_summary::with_seq(Tool::new("task_status", "One task in more detail: its state, whole plan, permission requests \
                that wait (with their approval ids and what they would do), error, and its latest answer, whole. Returns at once.")
                .arg("id", "integer", id))
                .read_only()
                .json(),
            Tool::new("tell_task", "Send a task a follow-up message: details, corrections, an answer to its question. It wakes the task up if it sleeps. Returns at once.")
                .arg("id", "integer", id)
                .arg("text", "string", "The message, self-contained.")
                .json(),
            Tool::new("answer_task", self.answer_task_about())
                .arg("id", "integer", id)
                .optional("decision", "string", "allow, allow_session (this and similar actions until the task ends) or deny. Not for a question: give answer instead.")
                .optional("answer", "string", "For a question: the option the user chose (its label as the task gave it) or the user's own words; for several questions, one answer per line in their order.")
                .optional("approval", "string", "The approval id from task_status; may be left out when the task waits for one only.")
                .json(),
            Tool::new("stop_task", "Stop what a task is doing now; it keeps its conversation and goes on when told (tell_task). Returns at once.").arg("id", "integer", id).json(),
            self.close_task_tool(),
            Tool::new("check_back", format!("When to go over your tasks again: a «{}» line comes with the state of every task still at work or waiting after this many minutes, so you can ask the user or plan the next round. Choose by what the tasks do: a few minutes for something about to end, longer for long work; 0 when nothing needs a look until a task has news (its news comes by itself anyway; work resting with its goal open has none, and the service keeps sparse rounds over it until you settle its goal or give it its next step). The latest call wins. Returns at once.", words::round()))
                .arg("minutes", "integer", "From 1 to 240; 0: no round until news.")
                .optional("reason", "string", "What you will look for, in a few words; it comes back with the round.")
                .json(),
        ]
        .into_iter()
        .chain(self.autopilot_tools(id))
        .chain(self.user_desk_tools(id))
        .chain(self.chat_tools(id))
        .chain(self.decision_tools(id))
        .chain(self.ledger_tools(id))
        .chain(self.ledger_action_tools())
        .chain(self.settle_item_tools())
        .chain(self.archive_tools(id))
        .chain(self.repeat_tools())
        .chain(self.status_tools())
        .chain(self.project_tools())
        .chain(self.plan_tools())
        .chain(self.instructions_tools())
        .chain(self.settings_tools())
        .chain(self.tell_tools())
        .collect()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        if let Some(done) = self.user_desk_call(name, args) {
            return Some(done);
        }
        Some(match name {
            "start_task" => self.start_task(args),
            "task_agents" => {
                let subscriptions = offer::said(self.offer.as_ref(), &self.subscriptions(), self.project.as_deref());
                Ok(vec![text(format!("{subscriptions}\n{}", self.runners_said()))])
            }
            "move_task" => self.move_task(args),
            "tasks" => self.tasks(args),
            project_summary::NAME => project_summary::read(self.service.as_ref(), self.me, args, || self.ledger()),
            "task_status" => self.task_status(args),
            "tell_task" => self.tell_task(args),
            "answer_task" => self.answer_task(args),
            "task_mode" if self.autopilot => self.task_mode(args),
            "stop_task" => self.stop_task(args),
            "close_task" => self.close_task(args),
            "chat_status" => self.chat_status(args),
            "close_chat" => self.close_chat(args),
            "decisions" => self.decisions(),
            "ask_later" => self.ask_later(args),
            "ledger" => self.ledger(),
            "reopen_goal" => self.reopen_goal(args),
            "goal_history" => self.goal_history(args),
            "note_goal" => self.note_goal(args),
            "archived_tasks" => self.archived_tasks(args),
            "reopen_task" => self.reopen_task(args),
            "check_back" => self.check_back(args),
            nova_agent::tell::TOOL => self.tell_user(args),
            "repeat_task" => self.repeat_task(args),
            "run_task_now" => self.run_task_now(args),
            "project_status" => self.project_status(),
            "tidy_project" => self.tidy_project(args),
            "plan" => self.plan(),
            "plan_set" => self.plan_set(args),
            "plan_note" => self.plan_note(args),
            "settle_note" => self.settle_note(args),
            settle_item::NAME => self.settle_item(args),
            "dispatcher_settings" => self.settings_command(args),
            instructions::NAME => self.set_instructions(args),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{wire::Role, Autonomy, Provider};
    use nova_agent::{wire::State, PlanItem, PlanStatus, Waiting};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    pub(super) type Reply = Box<dyn Fn(&Request) -> Result<Message, String> + Send + Sync>;

    /// A stand-in nova-agentd: answers from `reply`, keeps the requests.
    pub(super) struct Fake {
        pub(super) seen: Arc<Mutex<Vec<Request>>>,
        pub(super) reply: Reply,
    }

    impl Service for Fake {
        fn request(&self, req: Request) -> Result<Message, crate::tools::dispatch::Failure> {
            self.answer(req).map_err(crate::tools::dispatch::Failure::Refused)
        }
    }

    impl Fake {
        fn answer(&self, req: Request) -> Result<Message, String> {
            let reply = (self.reply)(&req);
            self.seen.lock().unwrap().push(req);
            reply
        }
    }

    pub(super) fn info(id: u64, parent: Option<u64>) -> SessionInfo {
        let mut info: SessionInfo = serde_json::from_value(json!({ "id": id, "provider": "codex", "cwd": "/home/u", "state": "working", "title": format!("задача {id}") })).unwrap();
        info.parent = parent;
        info
    }

    pub(super) fn brief(id: u64) -> Brief {
        let (text, last) = (String::new(), String::new());
        let (error, resume_at, asks) = (None, None, None);
        let title = format!("задача {id}");
        let (stopped, queued, text_cut) = (false, false, false);
        let earlier = String::new();
        Brief { goal: None, id, title, state: State::Waiting, plan: vec![], text, text_cut, earlier, pending: vec![], error, stopped, stalled: false, last, queued, resume_at, asks, shots: vec![], shot_count: 0 }
    }

    /// Dispatcher 1 (Codex, autonomy auto, profile «Шлюз»), its tasks 5 and
    /// 6 (on «Local agent», in ~/projects), and chat 7.
    pub(super) fn world(pending: Vec<Waiting>) -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = move |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::TurnInput { turn: 5 } => Message::Said { text: "Find one issue.\nKeep changes local.".into() },
                Request::TurnInput { .. } => return Err("stale turn".into()),
                Request::List => {
                    let mut me = info(1, None);
                    me.role = Role::Dispatcher;
                    me.autonomy = Autonomy::Auto;
                    me.profile = Some("Шлюз".into());
                    let mut local = info(6, Some(1));
                    (local.profile, local.cwd) = (Some("Local agent".into()), "/home/u/projects".into());
                    Message::Sessions { sessions: vec![me, info(5, Some(1)), local, info(7, None)], limits: vec![] }
                }
                Request::CreateTask { .. } => Message::Created { id: 9 },
                Request::Brief { id: 404 } => return Err("no session 404".into()),
                Request::Brief { id } => {
                    let mut b = brief(*id);
                    b.pending = pending.clone();
                    b.plan = vec![PlanItem { text: "собрать".into(), status: PlanStatus::Done }, PlanItem { text: "тесты".into(), status: PlanStatus::InProgress }];
                    b.last = "▸ $ cargo test".into();
                    Message::Brief { brief: b }
                }
                _ => Message::Ok,
            })
        };
        let fake = Fake { seen: seen.clone(), reply: Box::new(reply) };
        (Dispatch::new(Box::new(fake), Some(1)).with_profiles(profiles()), seen)
    }

    /// One profile of the user's: «Local agent», a local model that takes one task at once.
    fn profiles() -> Profiles {
        use nova_agent::profiles::{MemoryKeyring, Runner};
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("nova-dispatch-profiles-{}-{}/p.json", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let p = Profiles::new(path, Arc::new(MemoryKeyring::default()));
        let runner = Runner { slots: Some(1), about: "бесплатно, медленнее, для фона".into() };
        let local = Profile { aliases: Vec::new(), window: None, name: "Local agent".into(), kind: nova_agent::ApiKind::Anthropic, base_url: "http://192.0.2.29:8080".into(), model: Some("deepseek".into()), runner };
        p.save(local, Some("k"), None).unwrap();
        p
    }

    pub(super) fn said(result: Option<Result<Vec<Value>, String>>) -> String {
        match result.expect("a tool of this set") {
            Ok(content) => content[0]["text"].as_str().unwrap().to_string(),
            Err(err) => format!("error: {err}"),
        }
    }

    #[test]
    fn a_task_asked_the_way_subagents_are_is_taken() {
        let task = |v: Value| task_of(&v);
        assert_eq!(task(json!({ "task": "  прогони тесты  " })).unwrap(), "прогони тесты");
        assert_eq!(task(json!({ "description": "Тесты", "prompt": "Прогони cargo test" })).unwrap(), "Тесты\n\nПрогони cargo test");
        assert_eq!(task(json!({ "description": "тесты", "prompt": "Прогони тесты" })).unwrap(), "Прогони тесты", "the prompt has it");
        assert_eq!(task(json!({ "prompt": "Прогони тесты" })).unwrap(), "Прогони тесты");
        let err = task(json!({ "cwd": "~" })).unwrap_err();
        assert!(err.contains("`task`"), "{err}");
        assert!(task(json!({ "task": "  " })).is_err());
    }

    /// Subscriptions «Вторая» (Claude) and «Рабочий Codex» of the user's.
    fn logins() -> Accounts {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let logins = Accounts::new(std::env::temp_dir().join(format!("nova-dispatch-logins-{}-{n}/accounts.json", std::process::id())));
        logins.add(Provider::CLAUDE, "Вторая").unwrap();
        logins.add(Provider::CODEX, "Рабочий Codex").unwrap();
        logins
    }

    #[test]
    fn start_task_runs_on_the_subscription_the_user_named() {
        let (d, seen) = world(vec![]);
        let d = d.with_logins(logins());
        let ids: Vec<u32> = d.subscriptions().iter().map(|a| a.id).collect();
        let out = said(d.call("start_task", &json!({ "task": "задача A", "account": "вторая" })));
        assert!(out.contains("on subscription «Вторая»"), "{out}");
        {
            let seen = seen.lock().unwrap();
            let Request::CreateTask { agent, .. } = &seen[1] else { panic!() };
            assert_eq!((agent.provider, agent.profile.as_deref()), (Some(Provider::CLAUDE), None));
            assert_eq!(agent.login, Some(TaskLogin::Account(ids[0])), "the subscription is chosen at creation");
            assert_eq!(seen[2], Request::say(9, "задача A"));
        }
        let wrong = said(d.call("start_task", &json!({ "task": "x", "account": "Вторая", "provider": "codex" })));
        assert!(wrong.contains("Claude's, not codex's"), "{wrong}");
        let server = said(d.call("start_task", &json!({ "task": "x", "account": "Вторая", "profile": "Local agent" })));
        assert!(server.contains("name one of them"), "{server}");
        let gone = said(d.call("start_task", &json!({ "task": "x", "account": "Личная" })));
        assert!(gone.contains("no subscription «Личная»") && gone.contains("«Рабочий Codex» (Codex,"), "{gone}");
        let about = d.tools().into_iter().find(|t| t["name"] == "start_task").unwrap().to_string();
        assert!(about.contains("«Вторая» (Claude,"), "the dispatcher knows them: {about}");
    }

    #[test]
    fn start_task_makes_a_task_of_the_dispatcher_and_returns_at_once() {
        let (d, seen) = world(vec![]);
        let out = said(d.call("start_task", &json!({ "task": "  прогони тесты  ", "cwd": "~/projects/NovaOS" })));
        assert!(out.starts_with("Started task 9 «задача 9»"), "{out}");
        let seen = seen.lock().unwrap();
        let Request::CreateTask { cwd, autonomy, parent, agent } = &seen[1] else { panic!("{:?}", seen[1]) };
        assert_eq!((*autonomy, *parent), (Autonomy::Auto, 1));
        assert_eq!(*agent, TaskAgent::default(), "the service resolves omitted choices");
        assert_eq!(*cwd, nova_paths::xdg::home().join("projects/NovaOS").to_string_lossy());
        assert_eq!(seen[2], Request::say(9, "прогони тесты"));
        drop(seen);
        let (d, seen) = world(vec![]);
        said(d.call("start_task", &json!({ "task": "x", "provider": "claude", "model": "opus" })));
        let create = seen.lock().unwrap()[1].clone();
        let Request::CreateTask { agent, cwd, .. } = create else { panic!() };
        assert_eq!((agent.provider, agent.profile.as_deref(), agent.model.as_deref()), (Some(Provider::CLAUDE), None, Some("opus")));
        assert_eq!(cwd, "/home/u");
        assert!(said(d.call("start_task", &json!({ "task": " " }))).starts_with("error"));
        assert!(said(d.call("start_task", &json!({ "task": "x", "provider": "gpt" }))).contains("one of claude, codex"));
    }

    #[test]
    fn a_referenced_request_starts_through_the_same_goal_and_task_guards() {
        let (d, seen) = world(vec![]);
        let stale = said(d.call("start_task", &json!({ "request_turn": 4 })));
        assert!(stale.contains("stale turn"));
        assert_eq!(*seen.lock().unwrap(), [Request::TurnInput { turn: 4 }], "no orphan created");
        let brief = json!({ "request_turn": 5, "goal": "one issue", "done_when": "verified locally" });
        let out = said(d.call("start_task", &brief));
        assert!(out.starts_with("Started task 9"), "{out}");
        assert_eq!(said(d.call("start_task", &brief)), out);
        let seen = seen.lock().unwrap();
        let at = |f: fn(&Request) -> bool| seen.iter().position(f).unwrap();
        let create = at(|r| matches!(r, Request::CreateTask { parent: 1, .. }));
        let goal = at(|r| matches!(r, Request::Goal { id: 9, change } if change.goal.as_deref() == Some("one issue")));
        let tell = at(|r| matches!(r, Request::Say { id: 9, text, .. } if text == "Find one issue.\nKeep changes local."));
        assert!(create < goal && goal < tell);
        assert_eq!(seen.iter().filter(|r| matches!(r, Request::CreateTask { .. })).count(), 1);
        assert_eq!(seen.iter().filter(|r| matches!(r, Request::Say { .. })).count(), 1);
    }

    #[test]
    fn start_task_runs_on_the_profile_named_and_the_dispatcher_sees_them() {
        let (d, seen) = world(vec![]);
        let about = d.tools()[0]["inputSchema"]["properties"]["profile"]["description"].as_str().unwrap().to_string();
        assert!(about.contains("«Local agent» (the user's own model server, one task at a time (more wait in a queue)): бесплатно, медленнее, для фона"), "{about}");
        assert!(about.contains("«subscription»"), "{about}");
        said(d.call("start_task", &json!({ "task": "найди баги", "profile": "Local agent" })));
        let Request::CreateTask { agent, .. } = seen.lock().unwrap()[1].clone() else { panic!() };
        assert_eq!((agent.provider, agent.profile.as_deref()), (None, Some("Local agent")), "the profile's API decides the CLI");
        let (d, seen) = world(vec![]);
        said(d.call("start_task", &json!({ "task": "x", "profile": "subscription" })));
        let Request::CreateTask { agent, .. } = seen.lock().unwrap()[1].clone() else { panic!() };
        assert_eq!(agent.login, Some(TaskLogin::Main), "the CLI's main subscription, off its profile");
        assert!(said(d.call("start_task", &json!({ "task": "x", "profile": "GPU" }))).contains("no profile «GPU»: «Local agent»"));
        assert!(said(d.call("start_task", &json!({ "task": "x", "profile": "Local agent", "provider": "codex" }))).contains("runs on claude"));
    }

    #[test]
    fn a_task_the_limit_stopped_goes_on_by_itself_and_is_not_an_error() {
        let mut b = brief(3);
        b.state = State::Idle;
        b.error = Some("You've hit your limit".into());
        b.resume_at = Some(1_800_000_000_000);
        let line = task_line(&b, None);
        assert!(line.contains("goes on by itself at") && !line.contains("error:"), "{line}");
    }

    #[test]
    fn a_queued_task_says_so() {
        let mut b = brief(3);
        b.queued = true;
        assert!(task_line(&b, None).starts_with("3 «задача 3» — queued for its model server"));
    }

    #[test]
    fn tasks_lists_the_dispatchers_own_with_their_progress() {
        let (d, _) = world(vec![]);
        let out = said(d.call("tasks", &json!({})));
        let (mine, others) = out.split_once("\n\n").expect("the user's chats after a blank line");
        let lines: Vec<&str> = mine.lines().collect();
        assert_eq!(lines.len(), 2, "tasks 5 and 6, not the chat or the dispatcher: {out}");
        assert_eq!(lines[0], "5 «задача 5» — waiting for permission, on the Codex subscription, plan 1/2, now: тесты; last: ▸ $ cargo test");
        assert!(lines[1].starts_with("6 «задача 6» — waiting for permission, on «Local agent» (the user's own model server), plan"), "#705: {out}");
        assert!(others.starts_with("The user's own chats and other dispatchers' tasks, not yours") && others.contains("\n7 «задача 7» — working"), "the chat at work, apart: {others}");
    }

    #[test]
    fn task_status_tells_the_plan_and_what_waits() {
        let (d, _) = world(vec![Waiting { id: "a1".into(), what: "$ sudo apt install ripgrep".into(), reason: Some("root".into()), asked: String::new(), tool: None }]);
        let out = said(d.call("task_status", &json!({ "id": 5 })));
        assert!(out.contains("Plan 1/2:\n  ✓ собрать\n  ● тесты"), "{out}");
        assert!(out.contains("Waits for permission [approval a1]: $ sudo apt install ripgrep (root)"), "{out}");
        assert!(out.contains("\nRuns on the Codex subscription; works in /home/u\n"), "{out}");
        let local = said(d.call("task_status", &json!({ "id": 6 })));
        assert!(local.contains("\nRuns on «Local agent» (the user's own model server); works in /home/u/projects"), "#705: {local}");
        assert!(!local.contains("Codex"), "#705: the CLI a server goes through is not named: {local}");
        assert!(said(d.call("task_status", &json!({ "id": 404 }))).contains("no session 404"));
        assert!(said(d.call("task_status", &json!({ "id": 1 }))).contains("that is you"), "the dispatcher is no task");
    }

    /// A head of a longer answer says so: a dispatcher told the user a
    /// research report up to its cut as all there was (323, 2026-11-13).
    #[test]
    fn task_status_says_an_answer_is_only_its_beginning() {
        let whole = Brief { text: "Отчёт.".into(), ..brief(5) };
        assert!(status(&whole, None).ends_with("\nLatest answer: Отчёт."), "{}", status(&whole, None));
        let head = Brief { text: "## Отчёт…".into(), text_cut: true, ..brief(5) };
        let out = status(&head, None);
        assert!(out.contains("Latest answer, only its beginning (it is longer; ask the task for the part you need): ## Отчёт…"), "{out}");
    }

    /// A report, then a turn the task's CLI started by itself when its
    /// background subagent ended: the report is told too (subtask 335).
    #[test]
    fn task_status_tells_the_answers_of_turns_before_the_latest() {
        let b = Brief { text: "Субагент закончил.".into(), earlier: "## Отчёт\nКОНЕЦ".into(), ..brief(5) };
        let out = status(&b, None);
        let (report, latest) = (out.find("before it went on by itself (a background job of its ended): ## Отчёт\nКОНЕЦ"), out.find("Latest answer: Субагент"));
        assert!(report.is_some() && latest.is_some() && report < latest, "{out}");
    }

    /// Task 312's question was told in a line of 200 characters, its
    /// options lost: the dispatcher could not ask it (2026-11-13).
    #[test]
    fn task_status_tells_a_question_whole_with_its_options() {
        let long = "очень длинно. ".repeat(30);
        let asked = format!("Question 1 «Фраза в ход» (one to choose): {long}Как быть?\n  - Не слать в ход — ответ раньше\n  - Оставить");
        let q = Waiting { asked: asked.clone(), ..Waiting::new("q1", "Вопрос: очень длинно. очень…", None) };
        let out = status(&Brief { pending: vec![q], ..brief(5) }, None);
        assert!(out.contains(&format!("Asks the user [approval q1], put it to them as it is:\n{asked}")), "{out}");
        assert!(!out.contains("Waits for permission"), "{out}");
    }

    #[test]
    fn answer_task_picks_the_only_approval_or_asks_which() {
        let one = vec![Waiting { id: "a1".into(), what: "x".into(), reason: None, asked: String::new(), tool: None }];
        let (d, seen) = world(one.clone());
        assert_eq!(said(d.call("answer_task", &json!({ "id": 5, "decision": "allow" }))), "Task 5: allowed.");
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Answer { id: 5, approval: "a1".into(), decision: Decision::Allow }));
        let (d, _) = world(vec![]);
        assert!(said(d.call("answer_task", &json!({ "id": 5, "decision": "deny" }))).contains("waits for no permission"));
        let two = vec![one[0].clone(), Waiting { id: "a2".into(), what: "y".into(), reason: None, asked: String::new(), tool: None }];
        let (d, seen) = world(two);
        assert!(said(d.call("answer_task", &json!({ "id": 5, "decision": "deny" }))).contains("a1 (x), a2 (y)"));
        said(d.call("answer_task", &json!({ "id": 5, "decision": "allow_session", "approval": "a2" })));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Answer { id: 5, approval: "a2".into(), decision: Decision::AllowSession }));
        assert!(said(d.call("answer_task", &json!({ "id": 5, "decision": "maybe" }))).starts_with("error"));
        assert!(said(d.call("answer_task", &json!({ "id": 5, "approval": "a2" }))).contains("give answer"), "neither");
    }

    #[test]
    fn answer_task_answers_a_question_with_the_option_chosen() {
        let (d, seen) = world(vec![Waiting::new("q1", "Вопрос: Какой формат? (варианты: PDF / PNG)", None)]);
        assert_eq!(said(d.call("answer_task", &json!({ "id": 5, "answer": " PNG " }))), "Task 5: answered «PNG».");
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Reply { id: 5, approval: "q1".into(), answers: vec!["PNG".into()] }));
        said(d.call("answer_task", &json!({ "id": 5, "answer": "PDF\nНа рабочий стол", "decision": "deny" })));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Reply { id: 5, approval: "q1".into(), answers: vec!["PDF".into(), "На рабочий стол".into()] }), "an answer wins over a decision");
        said(d.call("answer_task", &json!({ "id": 5, "answer": ["PDF", "Загрузки"] })));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Reply { id: 5, approval: "q1".into(), answers: vec!["PDF".into(), "Загрузки".into()] }));
    }

    #[test]
    fn tell_stop_and_close_go_to_the_task() {
        let (d, seen) = world(vec![]);
        said(d.call("tell_task", &json!({ "id": 6, "text": "и ещё линтер" })));
        let wrong = said(d.call("tell_task", &json!({ "id": 6, "message": "и ещё" })));
        assert!(wrong.contains("text is missing") && wrong.contains("given: id, message"), "a wrong name is plain: {wrong}");
        said(d.call("stop_task", &json!({ "id": 6 })));
        said(d.call("close_task", &json!({ "id": 6 })));
        // #1102: close_task asks the user; it never closes.
        assert_eq!(*seen.lock().unwrap(), [Request::say(6, "и ещё линтер"), Request::Interrupt { id: 6 }, Request::AskArchive { id: 1, tasks: vec![6] }]);
        assert!(said(d.call("close_task", &json!({ "id": 1 }))).contains("that is you"));
        said(d.call("stop_task", &json!({ "id": "6" })));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Interrupt { id: 6 }), "an id sent as text, as a fast model does");
        assert!(said(d.call("stop_task", &json!({ "id": "шесть" }))).contains("whole number"));
        assert!(d.call("teleport", &json!({})).is_none());
    }

    #[test]
    fn check_back_asks_a_round_of_the_dispatcher_itself() {
        let (d, seen) = world(vec![]);
        assert!(said(d.call("check_back", &json!({ "minutes": 20, "reason": " сборка " }))).contains("in 20 min"));
        assert!(said(d.call("check_back", &json!({ "minutes": "0" }))).starts_with("No round"), "a number sent as text");
        assert_eq!(*seen.lock().unwrap(), [Request::CheckBack { id: 1, minutes: 20, reason: "сборка".into() }, Request::CheckBack { id: 1, minutes: 0, reason: String::new() }]);
        assert!(said(d.call("check_back", &json!({ "minutes": -5 }))).starts_with("error"));
        let wrong = said(d.call("check_back", &json!({ "delaySeconds": 120 })));
        assert!(wrong.contains("minutes is missing") && wrong.contains("given: delaySeconds"), "{wrong}");
        let nobody = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(|_| Ok(Message::Ok)) }), None);
        assert!(said(nobody.call("check_back", &json!({ "minutes": 5 }))).contains("no dispatcher"));
    }

    #[test]
    fn every_tool_says_it_returns_at_once_and_the_server_is_named() {
        let (d, _) = world(vec![]);
        let tools = d.tools();
        // And the three of the user's desktop (`user_desk.rs`), off autopilot too: not in `dispatcher::TOOLS`, so a mode that
        // asks puts a lend before the user as a card with its words.
        assert_eq!(tools.len(), 26 + 3, "as many as nova-agentd allows (`dispatcher::TOOLS`)");
        for t in &tools {
            assert!(t["description"].as_str().unwrap().contains("at once") || ["start_task", "project_status", "close_chat", "task_agents"].contains(&t["name"].as_str().unwrap()), "{t}");
        }
        let answer = tools.iter().find(|t| t["name"] == "answer_task").unwrap();
        assert!(answer["description"].as_str().unwrap().contains("the service refuses this"));
        let r = super::super::Registry::new(vec![Box::new(d)]).about(ABOUT);
        assert_eq!(r.identity().name, "dispatch");
    }
}
