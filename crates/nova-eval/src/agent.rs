// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The model under test: a dispatcher that hears a message and answers,
//! with the tool calls it made on the way ([`Dispatcher`]). [`Cli`] is the
//! real one: the CLI NovaOS runs for its dispatcher, through
//! [`nova_agent::Session`], started as nova-agentd starts it (eyes only,
//! its instructions, `nova-dispatch` as its tools, its fast model).

use nova_agent::{Config, Decision, Event, Session, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

/// The longest one turn of the dispatcher may take.
///
/// - Why: a dispatcher's turn only looks and delegates, and ends in
///   seconds on the subscription, in a minute or two on a slow local
///   model; a CLI that hangs would hold the whole run otherwise.
/// - What it cuts: that sample only: its CLI is stopped and the sample is
///   recorded as an error, left out of the pass rates (a slow server is
///   not a bad text).
/// - Who sees it: the person running the eval, in the summary's errors.
pub const TURN_LIMIT: Duration = Duration::from_secs(10 * 60);

/// What one turn did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Heard {
    /// The whole answer, as the voice would say it.
    pub text: String,
    pub calls: Vec<Called>,
    /// Why the turn went wrong (the CLI failed, exited or hung).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Called {
    /// Its name without the MCP server: «task_status», «Read».
    pub tool: String,
    pub input: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
}

pub trait Dispatcher {
    /// `message` said; returns once its turn is over.
    fn turn(&mut self, message: &str) -> Heard;
    /// The CLI's id of the session, once it started: where its own record
    /// of the turns is.
    fn session(&self) -> Option<String> {
        None
    }
    /// The model the CLI runs, once it said.
    fn model(&self) -> Option<String> {
        None
    }
}

/// The dispatcher's CLI.
pub struct Cli {
    session: Session,
    events: Receiver<Event>,
    /// The MCP server whose tools' names are cut to the bare name.
    server: String,
    session_id: Option<String>,
    model: Option<String>,
}

impl Cli {
    pub fn start(config: Config, server: &str) -> Result<Cli, String> {
        let (session, events) = Session::start(config, None).map_err(|e| format!("the dispatcher's CLI does not start: {e}"))?;
        Ok(Cli { session, events, server: server.to_string(), session_id: None, model: None })
    }
}

impl Dispatcher for Cli {
    fn session(&self) -> Option<String> {
        self.session_id.clone()
    }

    fn model(&self) -> Option<String> {
        self.model.clone()
    }

    fn turn(&mut self, message: &str) -> Heard {
        let mut heard = Heard::default();
        if let Err(err) = self.session.say(message) {
            heard.error = Some(format!("cannot say it: {err}"));
            return heard;
        }
        let until = Instant::now() + TURN_LIMIT;
        let mut text_id = None;
        let mut open = Open::default();
        loop {
            let event = match self.events.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    heard.error = Some(format!("no end of the turn in {} min", TURN_LIMIT.as_secs() / 60));
                    self.session.close();
                    return heard;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    heard.error.get_or_insert_with(|| "the CLI is gone".into());
                    return heard;
                }
            };
            match event {
                Event::Started { session, model, .. } => {
                    self.session_id = Some(session);
                    self.model = Some(model).filter(|m| !m.is_empty());
                }
                Event::Text { id, delta } => {
                    if text_id.as_ref().is_some_and(|t| *t != id) && !heard.text.ends_with('\n') {
                        heard.text.push('\n');
                    }
                    heard.text.push_str(&delta);
                    text_id = Some(id);
                }
                Event::ToolStarted { id, tool } => {
                    open.started(id, heard.calls.len());
                    heard.calls.push(called(&tool, &self.server));
                }
                Event::ToolFinished { id, ok, output } => {
                    if let Some(call) = open.finished(&id, &mut heard.calls) {
                        (call.ok, call.output) = (Some(ok), nova_agent::cut(&output, 2000));
                    }
                }
                // Its tools run without asking; anything else it asks for
                // is refused, as nobody would answer a voice's card.
                Event::Approval(a) => {
                    let mut call = called(&a.tool, &self.server);
                    (call.ok, call.output) = (Some(false), "asked for permission; the eval refused".into());
                    heard.calls.push(call);
                    let _ = self.session.answer(&a.id, Decision::Deny);
                }
                Event::Error(err) => heard.error = Some(err),
                Event::TurnFinished { ok, error } => {
                    if !ok {
                        heard.error = error.or_else(|| Some("the turn failed".into()));
                    }
                    return heard;
                }
                Event::Exited { code } => {
                    heard.error.get_or_insert_with(|| format!("the CLI exited ({code:?})"));
                    return heard;
                }
                _ => {}
            }
        }
    }
}

/// The calls that have not ended, by the id their result comes with:
/// calls made side by side end in any order.
#[derive(Default)]
struct Open(std::collections::HashMap<String, usize>);

impl Open {
    /// Call `id` is the one at `at` in the turn's calls.
    fn started(&mut self, id: String, at: usize) {
        self.0.insert(id, at);
    }

    /// The call that `id`'s result is of; a result of no call heard here
    /// (the CLI named it otherwise) is of the latest one still open.
    fn finished<'a>(&mut self, id: &str, calls: &'a mut [Called]) -> Option<&'a mut Called> {
        match self.0.remove(id) {
            Some(at) => calls.get_mut(at),
            None => calls.iter_mut().rev().find(|c| c.ok.is_none()),
        }
    }
}

fn called(tool: &Tool, server: &str) -> Called {
    let (name, input) = match tool {
        Tool::Command { command, .. } => ("Bash".to_string(), json!({ "command": command })),
        Tool::Edit { path, .. } => ("Edit".into(), json!({ "path": path })),
        Tool::Read { path } => ("Read".into(), json!({ "path": path })),
        Tool::Search { query } => ("Search".into(), json!({ "query": query })),
        Tool::Web { query } => ("Web".into(), json!({ "query": query })),
        Tool::Other { name, input } => (bare(name, server).to_string(), input.clone()),
    };
    Called { tool: name, input, ok: None, output: String::new() }
}

/// «dispatch · start_task» (as the events name an MCP tool) or
/// «mcp__dispatch__start_task» → «start_task»; another server's or a
/// built-in tool stays as it is.
pub fn bare<'a>(name: &'a str, server: &str) -> &'a str {
    let event = name.strip_prefix(server).and_then(|n| n.strip_prefix(" · "));
    let cli = || name.strip_prefix("mcp__").and_then(|n| n.strip_prefix(server)).and_then(|n| n.strip_prefix("__"));
    event.or_else(cli).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_goes_to_its_own_call_whatever_the_order() {
        let mut calls: Vec<Called> = ["/a", "/b"].iter().map(|p| called(&Tool::Read { path: (*p).into() }, "dispatch")).collect();
        let mut open = Open::default();
        open.started("t1".into(), 0);
        open.started("t2".into(), 1);
        // Made side by side: the first one ends first.
        open.finished("t1", &mut calls).unwrap().ok = Some(false);
        assert_eq!((calls[0].ok, calls[1].ok), (Some(false), None), "not the latest open call's");
        open.finished("t2", &mut calls).unwrap().ok = Some(true);
        assert_eq!((calls[0].ok, calls[1].ok), (Some(false), Some(true)));
        assert!(open.finished("t9", &mut calls).is_none(), "nothing is open");
    }

    #[test]
    fn tools_go_by_their_bare_names() {
        assert_eq!(bare("mcp__dispatch__start_task", "dispatch"), "start_task");
        assert_eq!(bare("dispatch · tasks", "dispatch"), "tasks");
        assert_eq!(bare("nova · windows", "dispatch"), "nova · windows");
        assert_eq!(bare("mcp__nova__windows", "dispatch"), "mcp__nova__windows");
        assert_eq!(bare("ToolSearch", "dispatch"), "ToolSearch");
        let c = called(&Tool::Other { name: "mcp__dispatch__close_task".into(), input: json!({ "id": 5 }) }, "dispatch");
        assert_eq!((c.tool.as_str(), &c.input), ("close_task", &json!({ "id": 5 })));
        assert_eq!(called(&Tool::Read { path: "/x".into() }, "dispatch").tool, "Read");
    }
}
