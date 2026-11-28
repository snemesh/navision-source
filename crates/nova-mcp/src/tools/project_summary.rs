// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's and its secretary's shared read of the service. A summary or one cited journal entry takes
//! one request on the caller's own door. The dispatcher comes from the session's environment, never from the model.

use super::{dispatch::{Ask, Failure, Service}, text, Args, Tool};
use nova_agent::wire::{Message, Request};
use serde_json::Value;

pub(super) const NAME: &str = "project_summary";

pub(super) fn tool() -> Value {
    Tool::new(NAME, "Read how the work stands: accepted results, blockers, next steps and recorded evidence. \
        Returns at once. To check one cited turn, command result or diff, use task_status with its id and seq.")
        .optional("since", "string", "Version from the last summary you reported. Omit for a fresh snapshot.")
        .read_only()
        .json()
}

pub(super) fn with_seq(tool: Tool) -> Tool {
    tool.optional("seq", "integer", "Journal entry cited by project_summary. Give its task id and seq to read that exact evidence.")
}

pub(super) fn read(
    service: &dyn Service, dispatcher: Option<u64>, args: &Value, legacy: impl FnOnce() -> Result<Vec<Value>, String>,
) -> Result<Vec<Value>, String> {
    let dispatcher = dispatcher.ok_or("no dispatcher session")?;
    let since = args.get("since").filter(|v| !v.is_null()).map(|_| Args(args).text("since")).transpose()?;
    match service.reply(Request::ProjectSummary { dispatcher, since }, |m| match m {
        Message::ProjectSummary { summary } => Ok(summary),
        other => Err(Box::new(other)),
    }) {
        Ok(summary) => Ok(vec![text(summary.render())]),
        // Older builds reject a new request while decoding it, before either door handles it. Only that specific
        // reply selects the legacy read: a broken connection or a scope refusal stays visible to the caller.
        Err(Failure::Refused(why)) if why.starts_with("bad request: unknown variant `project_summary`") => {
            let mut out = vec![text("Legacy overview. This nova-agentd supplies current state without versioned changes or evidence links. \
                Use task_status(id) for details.")];
            out.extend(legacy()?);
            Ok(out)
        }
        Err(why) => Err(why.into()),
    }
}

pub(super) fn evidence(service: &dyn Service, dispatcher: Option<u64>, id: u64, args: &Value) -> Result<Vec<Value>, String> {
    let dispatcher = dispatcher.ok_or("only a dispatcher or its secretary reads project evidence")?;
    let seq = args["seq"].as_str().and_then(|s| s.trim().parse().ok()).map_or_else(|| Args(args).int("seq"), Ok)?;
    match service.reply(Request::ProjectEvidence { dispatcher, id, seq }, |m| match m {
        Message::Said { text } => Ok(text),
        other => Err(Box::new(other)),
    }) {
        Ok(entry) => Ok(vec![text(entry)]),
        Err(Failure::Refused(why)) if why.starts_with("bad request: unknown variant `project_evidence`") => {
            Err("This nova-agentd cannot read an exact journal entry. task_status with only id reads the latest brief.".into())
        }
        Err(why) => Err(why.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Unreachable;

    impl Service for Unreachable {
        fn request(&self, _: Request) -> Result<Message, Failure> { Err(Failure::Unreachable("connection closed".into())) }
    }

    #[test]
    fn a_broken_door_is_not_treated_as_an_old_service() {
        let result = read(&Unreachable, Some(12), &json!({}), || panic!("no fallback on transport errors"));
        assert_eq!(result.unwrap_err(), "connection closed");
    }
}
