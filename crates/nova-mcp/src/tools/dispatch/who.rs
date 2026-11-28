// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who does a dispatcher's task: its CLI, the subscription of that CLI,
//! its model and effort — named at `start_task` or changed later with
//! `move_task` for the task's next turns. The dispatcher chooses them;
//! what Settings choose for tasks runs when it names nothing
//! ([`super::offer`] tells both), and a model server of the user's (a
//! local model) is never among its choices here: that stays `start_task`'s
//! `profile`, which the service lets by only when the user asked.
//!
//! A change waits for the task's turn: `move_task` refuses a task at work
//! or waiting for an answer. On the same CLI the conversation goes on
//! whole — subscriptions of one CLI share their folder of conversations
//! (`nova_agent::accounts`), Claude Code resumes with the new `--model`
//! and `--effort`, Codex's `thread/resume` takes the new model and
//! `turn/start` the effort. Another CLI starts a session of its own and is
//! handed the chat ([`Request::UseAgent`], `docs/system-brain/switch-agent.md`).

use super::{logins, offer, runner, Dispatch};
use nova_agent::{
    accounts::Account,
    wire::{Request, SessionInfo, State},
    Provider,
};
use serde_json::Value;

/// A login named by `account`: a subscription of the user's, or a CLI's
/// own login ([`offer::OWN`]).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Login {
    /// Its CLI; `None`: the user's own login of whichever CLI the task runs.
    pub provider: Option<Provider>,
    /// The subscription; `None`: the user's own login.
    pub id: Option<u32>,
    pub name: String,
}

impl Login {
    fn of(account: &Account) -> Login {
        Login { provider: Some(account.provider), id: Some(account.id), name: format!("subscription «{}»", account.name) }
    }
}

/// A word that sets a model or effort back to what Settings choose.
const DEFAULT: &str = "default";

/// Field `name` of the call, trimmed; `None`: left out or empty.
fn field<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name].as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// A model or effort as the service takes it: [`DEFAULT`] is empty, which
/// means Settings' choice again.
fn setting(args: &Value, name: &str) -> Option<String> {
    field(args, name).map(|v| if v.eq_ignore_ascii_case(DEFAULT) { String::new() } else { v.to_string() })
}

/// What another CLI does not take over from the one before.
const OTHER_CLI: &str = "Another CLI starts a session of its own: it is handed the chat — the user's words whole, the latest answer, \
     the files changed, the rest picked or summed up, and the whole conversation as a file — not the old CLI's working memory \
     (what its tools returned, the files it read); the next turn may need to look at the files again.";

impl Dispatch {
    /// The login `account` names, checked against the CLI (`named`) and the
    /// model server (`server`) the call names too.
    pub(super) fn login_of(&self, args: &Value, server: Option<&str>, named: Option<Provider>) -> Result<Option<Login>, String> {
        let Some(asked) = field(args, "account") else { return Ok(None) };
        let login = if asked.eq_ignore_ascii_case(offer::OWN) {
            Login { provider: named, id: None, name: "the user's own login".into() }
        } else {
            let list = self.subscriptions();
            let Some(account) = logins::find(&list, asked) else {
                return Err(format!("no subscription «{asked}»: {}, or «{}» for the user's own login", logins::said(&list), offer::OWN));
            };
            Login::of(account)
        };
        if let Some(p) = server {
            return Err(format!("«{asked}» is a login and «{p}» a model server: name one of them"));
        }
        match (named, login.provider) {
            (Some(named), Some(cli)) if named != cli => return Err(format!("{} is {}'s, not {named}'s", login.name, cli.label())),
            _ => {}
        }
        Ok(Some(login))
    }

    /// `effort` checked for the CLI and model it will run with.
    pub(super) fn effort_of(&self, args: &Value, provider: Provider, model: Option<&str>) -> Result<Option<String>, String> {
        let Some(effort) = setting(args, "effort") else { return Ok(None) };
        if !effort.is_empty() {
            offer::effort_ok(provider, &effort, || self.offer.models(provider), model)?;
        }
        Ok(Some(effort))
    }

    /// Set a new task's effort before its first word, on the effective CLI.
    pub(super) fn set_task_effort(&self, id: u64, effort: Option<String>) -> Result<String, String> {
        let Some(effort) = effort.filter(|e| !e.is_empty()) else { return Ok(String::new()) };
        let runs = self.sessions()?.into_iter().find(|s| s.id == id).map(|s| s.provider);
        match runs.map(|p| offer::effort_ok(p, &effort, || self.offer.models(p), None)) {
            Some(Err(why)) => Ok(format!(", its effort left to Settings ({why})")),
            _ => {
                self.done(Request::Effort { id, effort: Some(effort.clone()) })?;
                Ok(format!(", effort «{effort}»"))
            }
        }
    }

    /// `move_task`: another subscription, CLI, model or effort for a task
    /// of the dispatcher's that is not at work, from its next turn.
    pub(super) fn move_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let sessions = self.sessions()?;
        let info = sessions.iter().find(|s| s.id == id).ok_or_else(|| format!("no task {id}"))?;
        if !super::project::own(&sessions, id, self.me) {
            return Err(format!("task {id} is not yours: who does the user's work is their choice"));
        }
        match info.state {
            State::Working => return Err(format!("task {id} is at work now: move it when its turn is over, or stop_task it first")),
            State::Waiting => return Err(format!("task {id} waits for an answer: answer it first, or stop_task it")),
            _ => {}
        }
        let named = match field(args, "provider") {
            None => None,
            Some(p) => {
                let found = nova_agent::providers::find(p).map(|a| a.id());
                Some(found.ok_or_else(|| format!("provider must be one of {}, not {p}", nova_agent::providers::ids()))?)
            }
        };
        let login = self.login_of(args, None, named)?;
        let to = named.or(login.as_ref().and_then(|l| l.provider)).unwrap_or(info.provider);
        let model = setting(args, "model");
        let effort = self.effort_of(args, to, model.as_deref().filter(|m| !m.is_empty()).or(info.model.as_deref().filter(|_| to == info.provider)))?;
        if login.is_none() && model.is_none() && effort.is_none() && to == info.provider {
            return Err("name what to change: account, provider, model or effort".into());
        }
        let other_cli = to != info.provider;
        if other_cli {
            // Changing CLI and subscription is one transition, even if the selected login disappeared.
            let model = model.clone().filter(|m| !m.is_empty());
            let on = login.as_ref().map(|l| l.id.map_or(nova_agent::wire::TaskLogin::Own, nova_agent::wire::TaskLogin::Account));
            self.done(Request::UseAgent { id, provider: to, profile: None, model, login: on })?;
        } else if let Some(model) = &model {
            self.done(Request::Configure { id, model: Some(model.clone()), autonomy: None })?;
        }
        if let Some(login) = login.as_ref().filter(|_| !other_cli) {
            self.done(Request::UseAccount { id, account: login.id })?;
        }
        if let Some(effort) = effort {
            self.done(Request::Effort { id, effort: Some(effort) })?;
        }
        let now = self.sessions()?.into_iter().find(|s| s.id == id);
        let how = match other_cli {
            true => OTHER_CLI.to_string(),
            false => format!(
                "Its {} conversation goes on where it was: nothing of it is lost.",
                info.provider.label()
            ),
        };
        Ok(vec![super::text(format!(
            "Task {id} goes on from its next turn {}. {how} Something it left running in the background holds the change until it ends.",
            now.as_ref().map_or_else(String::new, said)
        ))])
    }
}

/// Where a task runs now, with its model and effort.
fn said(info: &SessionInfo) -> String {
    let model = info.model.as_deref().map_or("Settings' model".to_string(), |m| format!("model «{m}»"));
    let effort = info.effort.as_deref().map_or("Settings' effort".to_string(), |e| format!("effort «{e}»"));
    format!("{}, {model}, {effort}", runner(info))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{dispatch::tests::{info, Fake}, ToolSet};
    use nova_agent::{accounts::Accounts, wire::Message};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// Dispatcher 1 with task 5 (idle, Claude on its own login) and task
    /// 6 (at work), and subscriptions «Рабочая» (Claude) and «Личная» (Codex).
    fn dispatch() -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let state = Arc::new(Mutex::new({
            let mut idle = info(5, Some(1));
            (idle.provider, idle.state) = (Provider::CLAUDE, State::Idle);
            vec![info(1, None), idle, info(6, Some(1)), info(7, None)]
        }));
        let sessions = state.clone();
        let fake = Fake {
            seen: seen.clone(),
            reply: Box::new(move |req| {
                let mut s = sessions.lock().unwrap();
                if let Request::List = req {
                    return Ok(Message::Sessions { sessions: s.clone(), limits: vec![] });
                }
                let id = match req {
                    Request::UseAccount { id, .. } | Request::UseAgent { id, .. } | Request::Configure { id, .. } | Request::Effort { id, .. } => *id,
                    _ => return Ok(Message::Ok),
                };
                let t = s.iter_mut().find(|x| x.id == id).expect("a task of the fixture");
                match req {
                    Request::UseAccount { account, .. } => t.account = *account,
                    Request::UseAgent { provider, model, login, .. } => {
                        (t.provider, t.model) = (*provider, model.clone());
                        t.account = match login { Some(nova_agent::wire::TaskLogin::Account(id)) => Some(*id), _ => None };
                    }
                    Request::Configure { model, .. } => t.model = model.clone().filter(|m| !m.is_empty()),
                    Request::Effort { effort, .. } => t.effort = effort.clone().filter(|e| !e.is_empty()),
                    _ => {}
                }
                Ok(Message::Ok)
            }),
        };
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let logins = Accounts::new(std::env::temp_dir().join(format!("nova-dispatch-who-{}-{n}/accounts.json", std::process::id())));
        logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        logins.add(Provider::CODEX, "Личная").unwrap();
        let d = Dispatch::new(Box::new(fake), Some(1)).with_logins(logins).with_offer(Box::new(offer::tests::Fixed));
        (d, seen)
    }

    fn call(d: &Dispatch, args: Value) -> Result<String, String> {
        d.call("move_task", &args).unwrap().map(|v| v[0]["text"].as_str().unwrap().to_string())
    }

    fn sent(seen: &Arc<Mutex<Vec<Request>>>) -> Vec<Request> {
        seen.lock().unwrap().iter().filter(|r| !matches!(r, Request::List)).cloned().collect()
    }

    #[test]
    fn an_idle_task_moves_to_another_subscription_model_and_effort_of_its_cli() {
        let (d, seen) = dispatch();
        let id = d.subscriptions()[0].id;
        let out = call(&d, json!({ "id": 5, "account": "рабочая", "model": "haiku", "effort": "low" })).unwrap();
        assert_eq!(
            sent(&seen),
            [
                Request::Configure { id: 5, model: Some("haiku".into()), autonomy: None },
                Request::UseAccount { id: 5, account: Some(id) },
                Request::Effort { id: 5, effort: Some("low".into()) },
            ]
        );
        assert!(out.contains("model «haiku», effort «low»") && out.contains("nothing of it is lost"), "{out}");
        // Back to Settings' choice, and to the user's own login.
        seen.lock().unwrap().clear();
        call(&d, json!({ "id": "5", "account": "own", "model": "default", "effort": "default" })).unwrap();
        assert_eq!(
            sent(&seen),
            [
                Request::Configure { id: 5, model: Some(String::new()), autonomy: None },
                Request::UseAccount { id: 5, account: None },
                Request::Effort { id: 5, effort: Some(String::new()) },
            ]
        );
    }

    #[test]
    fn a_subscription_of_another_cli_hands_the_chat_over_and_says_what_is_lost() {
        let (d, seen) = dispatch();
        let codex = d.subscriptions()[1].id;
        let out = call(&d, json!({ "id": 5, "account": "Личная", "model": "gpt-6-luna", "effort": "minimal" })).unwrap();
        assert_eq!(
            sent(&seen),
            [
                Request::UseAgent { id: 5, provider: Provider::CODEX, profile: None, model: Some("gpt-6-luna".into()),
                    login: Some(nova_agent::wire::TaskLogin::Account(codex)) },
                Request::Effort { id: 5, effort: Some("minimal".into()) },
            ]
        );
        assert!(out.contains("not the old CLI's working memory"), "{out}");
    }

    #[test]
    fn not_a_task_at_work_another_ones_or_a_wrong_effort() {
        let (d, seen) = dispatch();
        assert!(call(&d, json!({ "id": 6, "model": "opus" })).unwrap_err().contains("at work"));
        assert!(call(&d, json!({ "id": 7, "model": "opus" })).unwrap_err().contains("not yours"));
        assert!(call(&d, json!({ "id": 1, "model": "opus" })).unwrap_err().contains("dispatcher"));
        assert!(call(&d, json!({ "id": 5 })).unwrap_err().contains("name what to change"));
        assert!(call(&d, json!({ "id": 5, "effort": "turbo" })).unwrap_err().contains("not «turbo»"));
        assert!(call(&d, json!({ "id": 5, "account": "Личная", "provider": "claude" })).unwrap_err().contains("Codex's"));
        assert!(sent(&seen).is_empty(), "nothing changed: {:?}", sent(&seen));
    }
}
