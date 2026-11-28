// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What NovaOS asks of a running Claude Code besides messages, as its
//! `control_request`s (2.1.311, tried live 2026-10-27, recorded in
//! `tests/fixtures/claude-subagents.jsonl`): `set_permission_mode` (answered
//! with the mode), `stop_task` (the job's end follows as its
//! `task_notification`) and `rewind_files` (answered with `canRewind` and,
//! for a dry run, `filesChanged`). Also the permission modes by their
//! CLI names, and the answer to a plan handed over for approval.

use crate::words::agents as w;
use crate::{
    event::{Event, Rewound},
    Autonomy, Control,
};
use serde_json::{json, Value};
use std::collections::HashMap;

/// What going back to a Claude Code checkpoint does not cover: its file
/// history keeps only what its own Edit and Write tools change.
pub fn note() -> &'static str {
    w::claude_note()
}

/// Ids of our control requests: what their answers are about.
const MODE: &str = "nova-mode-";
const STOP: &str = "nova-stop-";
const REWIND: &str = "nova-rewind-";

/// Our control requests waiting for an answer.
#[derive(Default)]
pub(super) struct Controls {
    next: u64,
    /// A rewind's request id → its checkpoint and whether it is dry.
    rewinds: HashMap<String, (String, bool)>,
    /// The files a dry run found, by checkpoint: the rewind itself answers
    /// without them.
    previewed: HashMap<String, Vec<String>>,
    /// A mode's request id → the mode asked for and the one before it.
    modes: HashMap<String, (Autonomy, Autonomy)>,
}

impl Controls {
    /// The request that does `control`; `now`: the mode in force.
    pub(super) fn request(&mut self, control: &Control, now: Autonomy) -> Vec<String> {
        self.next += 1;
        let (id, request) = match control {
            // Asked and answered by [`super::mcp`].
            Control::Mcp { .. } => return Vec::new(),
            Control::Mode(mode) => {
                let id = format!("{MODE}{}", self.next);
                self.modes.insert(id.clone(), (*mode, now));
                (id, json!({ "subtype": "set_permission_mode", "mode": live_name(*mode) }))
            }
            Control::StopJob(job) => (format!("{STOP}{}", self.next), json!({ "subtype": "stop_task", "task_id": job })),
            Control::Rewind { checkpoint, dry } => {
                let id = format!("{REWIND}{}", self.next);
                self.rewinds.insert(id.clone(), (checkpoint.clone(), *dry));
                let mut request = json!({ "subtype": "rewind_files", "user_message_id": checkpoint });
                if *dry {
                    request["dry_run"] = json!(true);
                }
                (id, request)
            }
        };
        vec![json!({ "type": "control_request", "request_id": id, "request": request }).to_string()]
    }

    /// The answer to one of our requests: what it means for the window,
    /// nothing when it is not ours or tells nothing. A mode the CLI refused
    /// is told with the mode still in force, so the session keeps that.
    pub(super) fn answered(&mut self, response: &Value) -> Vec<Event> {
        let Some(id) = response["request_id"].as_str() else { return Vec::new() };
        let error = (response["subtype"].as_str() == Some("error")).then(|| response["error"].as_str().unwrap_or(w::failed()).to_string());
        if let Some((checkpoint, dry)) = self.rewinds.remove(id) {
            let r = &response["response"];
            let refused = (r["canRewind"].as_bool() == Some(false)).then(|| r["error"].as_str().unwrap_or(w::no_way_back()).to_string());
            let files: Vec<String> = match r["filesChanged"].as_array() {
                Some(files) => files.iter().filter_map(Value::as_str).map(String::from).collect(),
                None => self.previewed.get(&checkpoint).cloned().unwrap_or_default(),
            };
            if dry {
                self.previewed.insert(checkpoint.clone(), files.clone());
            } else {
                self.previewed.remove(&checkpoint);
            }
            return vec![Event::Rewound(Rewound { checkpoint, dry, files, error: error.or(refused), note: Some(note().into()) })];
        }
        if let Some((mode, before)) = self.modes.remove(id) {
            return match error {
                Some(error) => vec![Event::Error(w::mode_kept(&error)), Event::Mode { mode: before }],
                None => vec![Event::Mode { mode }],
            };
        }
        if id.starts_with(STOP) {
            return error.map(|e| Event::Error(w::not_stopped(&e))).into_iter().collect();
        }
        Vec::new()
    }

    /// Whether the response `id` answers one of ours.
    pub(super) fn ours(id: &str) -> bool {
        [MODE, STOP, REWIND].iter().any(|p| id.starts_with(p))
    }
}

/// The mode's name on the command line (2.1.311 lists `manual` there, not
/// `default`).
pub(super) fn arg_name(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Ask => "manual",
        other => live_name(other),
    }
}

/// The mode's name in the SDK's protocol (`PermissionMode`).
pub(super) fn live_name(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Ask => "default",
        Autonomy::AcceptEdits => "acceptEdits",
        Autonomy::Plan => "plan",
        Autonomy::Reviewed => "auto",
        Autonomy::Auto => "bypassPermissions",
    }
}

/// A mode as Claude Code names it (`system/init`'s `permissionMode`);
/// `dontAsk` (deny what is not allowed) has no mode of ours.
pub(super) fn mode_of(name: &str) -> Option<Autonomy> {
    Some(match name {
        "default" | "manual" => Autonomy::Ask,
        "acceptEdits" => Autonomy::AcceptEdits,
        "plan" => Autonomy::Plan,
        "auto" => Autonomy::Reviewed,
        "bypassPermissions" => Autonomy::Auto,
        _ => return None,
    })
}

/// The answer to a plan handed over for approval (`ExitPlanMode`): allowed,
/// the agent leaves plan mode for `after` (the mode it planned from);
/// allowed for the session («Принять и дальше автономно»), for acting on
/// its own, asking nothing; denied, it plans on. Returns the answer and the mode the agent works in after it.
pub(super) fn plan_answer(input: &Value, decision: crate::Decision, after: Autonomy) -> (Value, Option<Autonomy>) {
    use crate::Decision;
    let set = |mode: Autonomy| json!([{ "type": "setMode", "mode": live_name(mode), "destination": "session" }]);
    match decision {
        Decision::Allow => (json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": set(after) }), Some(after)),
        Decision::AllowSession => (json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": set(Autonomy::Auto) }), Some(Autonomy::Auto)),
        Decision::Deny => (json!({ "behavior": "deny", "message": "The user did not accept this plan yet: stay in plan mode, ask what to change and present a revised plan." }), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_go_by_their_cli_names_both_ways() {
        for mode in Autonomy::ALL {
            assert_eq!(mode_of(live_name(mode)), Some(mode));
            assert_eq!(mode_of(arg_name(mode)), Some(mode));
        }
        assert_eq!(mode_of("dontAsk"), None);
    }

    #[test]
    fn requests_and_their_answers() {
        let mut c = Controls::default();
        let line: Value = serde_json::from_str(&c.request(&Control::Mode(Autonomy::Plan), Autonomy::Ask)[0]).unwrap();
        assert_eq!((line["request"]["subtype"].as_str(), line["request"]["mode"].as_str()), (Some("set_permission_mode"), Some("plan")));
        let id = line["request_id"].as_str().unwrap().to_string();
        assert!(Controls::ours(&id));
        assert_eq!(c.answered(&json!({ "subtype": "success", "request_id": id, "response": { "mode": "plan" } })), [Event::Mode { mode: Autonomy::Plan }]);
        // Refused (2.1.311 without --allow-dangerously-skip-permissions): the mode before stays.
        let bypass: Value = serde_json::from_str(&c.request(&Control::Mode(Autonomy::Auto), Autonomy::Plan)[0]).unwrap();
        let refused = c.answered(&json!({ "subtype": "error", "request_id": bypass["request_id"], "error": "Cannot set permission mode to bypassPermissions" }));
        assert!(matches!(&refused[..], [Event::Error(_), Event::Mode { mode: Autonomy::Plan }]), "{refused:?}");
        // A dry run lists the files; the rewind itself answers without them.
        let dry: Value = serde_json::from_str(&c.request(&Control::Rewind { checkpoint: "u1".into(), dry: true }, Autonomy::Ask)[0]).unwrap();
        assert_eq!((dry["request"]["user_message_id"].as_str(), dry["request"]["dry_run"].as_bool()), (Some("u1"), Some(true)));
        let answer = c.answered(&json!({ "subtype": "success", "request_id": dry["request_id"], "response": { "canRewind": true, "filesChanged": ["/p/a.txt"], "insertions": 0, "deletions": 1 } }));
        let [Event::Rewound(r)] = &answer[..] else { panic!("{answer:?}") };
        assert_eq!((r.dry, r.files.as_slice(), r.error.as_deref()), (true, &["/p/a.txt".to_string()][..], None));
        let go: Value = serde_json::from_str(&c.request(&Control::Rewind { checkpoint: "u1".into(), dry: false }, Autonomy::Ask)[0]).unwrap();
        assert!(go["request"].get("dry_run").is_none());
        let answer = c.answered(&json!({ "subtype": "success", "request_id": go["request_id"], "response": { "canRewind": true, "skippedLinks": 0 } }));
        let [Event::Rewound(r)] = &answer[..] else { panic!() };
        assert_eq!((r.dry, r.files.len()), (false, 1), "the files the dry run found");
        let refused: Value = serde_json::from_str(&c.request(&Control::Rewind { checkpoint: "u0".into(), dry: true }, Autonomy::Ask)[0]).unwrap();
        let answer = c.answered(&json!({ "subtype": "success", "request_id": refused["request_id"], "response": { "canRewind": false, "error": "No file checkpoint found for this message." } }));
        let [Event::Rewound(r)] = &answer[..] else { panic!() };
        assert_eq!(r.error.as_deref(), Some("No file checkpoint found for this message."));
        let stop: Value = serde_json::from_str(&c.request(&Control::StopJob("b2".into()), Autonomy::Ask)[0]).unwrap();
        assert_eq!(stop["request"]["task_id"], "b2");
        assert!(c.answered(&json!({ "subtype": "success", "request_id": stop["request_id"], "response": {} })).is_empty(), "its end comes as the job's");
    }

    #[test]
    fn an_accepted_plan_leaves_plan_mode_and_a_refused_one_stays() {
        let input = json!({ "plan": "1. a" });
        let (allow, after) = plan_answer(&input, crate::Decision::Allow, Autonomy::Ask);
        assert_eq!((allow["updatedPermissions"][0]["mode"].as_str(), after), (Some("default"), Some(Autonomy::Ask)));
        let (alone, after) = plan_answer(&input, crate::Decision::AllowSession, Autonomy::Ask);
        assert_eq!((alone["updatedPermissions"][0]["mode"].as_str(), after), (Some("bypassPermissions"), Some(Autonomy::Auto)));
        let (deny, after) = plan_answer(&input, crate::Decision::Deny, Autonomy::Ask);
        assert_eq!((deny["behavior"].as_str(), after), (Some("deny"), None));
    }
}
