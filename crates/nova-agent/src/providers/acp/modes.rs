// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's permission modes on an ACP agent, two ways at once:
//!
//! - the agent's own mode (`session/set_mode`, or its config option of
//!   category `mode`), chosen by [`AgentSpec::modes`] or guessed by name
//!   from the ids agents use (Gemini CLI's `default`/`autoEdit`/`yolo`/`plan`,
//!   Qwen Code's `auto-edit`, goose's `approve`/`smart_approve`/`auto`/`chat`,
//!   OpenCode's `build`/`plan`, Claude's `acceptEdits`/`bypassPermissions`);
//! - its permission requests, answered here where the mode already says
//!   the answer ([`Answer`]): an agent whose modes do not match NovaOS's
//!   (OpenCode asks or not by its own config) still works as chosen.
//!
//! [`AgentSpec::modes`]: super::spec::AgentSpec::modes

use crate::Autonomy;
use std::collections::BTreeMap;

/// The modes an ACP agent works in, in the menu's order. No `Reviewed`:
/// ACP has no reviewer model of the client's.
pub const MODES: [Autonomy; 4] = [Autonomy::Ask, Autonomy::AcceptEdits, Autonomy::Plan, Autonomy::Auto];

/// `autonomy`'s word in `agents.json`'s `modes`.
pub fn word(autonomy: Autonomy) -> &'static str {
    match autonomy {
        Autonomy::Ask | Autonomy::Reviewed => "ask",
        Autonomy::AcceptEdits => "accept_edits",
        Autonomy::Plan => "plan",
        Autonomy::Auto => "auto",
    }
}

/// Agents' mode ids for each mode, the likeliest first.
fn guesses(autonomy: Autonomy) -> &'static [&'static str] {
    match autonomy {
        Autonomy::Plan => &["plan", "chat", "read-only", "readonly", "read_only"],
        Autonomy::Ask | Autonomy::Reviewed => &["default", "approve", "ask", "manual", "build", "code"],
        Autonomy::AcceptEdits => &["acceptEdits", "accept_edits", "autoEdit", "auto-edit", "auto_edit", "smart_approve", "default", "build", "code"],
        Autonomy::Auto => &["bypassPermissions", "yolo", "auto", "full-access", "full_access", "build", "code"],
    }
}

/// The agent's mode for `autonomy` among `available` (its mode ids): the
/// one `chosen` names, else the first guess it has; `None`: none fits, and
/// its mode is left as it is.
pub fn pick(autonomy: Autonomy, available: &[String], chosen: &BTreeMap<String, String>) -> Option<String> {
    if let Some(id) = chosen.get(word(autonomy)) {
        return available.iter().find(|a| *a == id).cloned();
    }
    guesses(autonomy).iter().find_map(|g| available.iter().find(|a| a.eq_ignore_ascii_case(g))).cloned()
}

/// NovaOS's mode the agent's mode `id` is, for [`crate::Event::Mode`]:
/// the one it would be picked for.
pub fn of(id: &str, available: &[String], chosen: &BTreeMap<String, String>) -> Option<Autonomy> {
    MODES.into_iter().find(|&a| pick(a, available, chosen).as_deref() == Some(id))
}

/// What becomes of a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    /// The user is asked.
    Ask,
}

/// What `autonomy` says of a request for a tool of ACP kind `kind`
/// (`execute`, `edit`, `read`…); `read_only`: the agent only looks.
pub fn answer(autonomy: Autonomy, read_only: bool, kind: &str) -> Answer {
    let looks = matches!(kind, "read" | "search" | "think" | "fetch");
    let edits = matches!(kind, "edit" | "delete" | "move");
    match autonomy {
        _ if read_only || autonomy == Autonomy::Plan => {
            // Leaving plan mode is the user's (the plan card).
            if looks {
                Answer::Allow
            } else if kind == "switch_mode" && !read_only {
                Answer::Ask
            } else {
                Answer::Deny
            }
        }
        Autonomy::Auto => Answer::Allow,
        Autonomy::AcceptEdits if edits || looks => Answer::Allow,
        _ => Answer::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn modes_are_guessed_from_the_agents_own_ids() {
        let none = BTreeMap::new();
        let gemini = ids(&["default", "autoEdit", "yolo", "plan"]);
        let picked: Vec<_> = MODES.iter().map(|&a| pick(a, &gemini, &none)).collect();
        assert_eq!(picked, [Some("default".into()), Some("autoEdit".into()), Some("plan".into()), Some("yolo".into())]);
        let goose = ids(&["auto", "approve", "smart_approve", "chat"]);
        assert_eq!(pick(Autonomy::Ask, &goose, &none).as_deref(), Some("approve"));
        assert_eq!(pick(Autonomy::Plan, &goose, &none).as_deref(), Some("chat"));
        assert_eq!(of("smart_approve", &goose, &none), Some(Autonomy::AcceptEdits));
        let opencode = ids(&["build", "plan"]);
        assert_eq!(pick(Autonomy::Auto, &opencode, &none).as_deref(), Some("build"));
        assert_eq!(of("build", &opencode, &none), Some(Autonomy::Ask), "the first mode it is picked for");
        assert_eq!(pick(Autonomy::Plan, &ids(&["one"]), &none), None, "nothing fits: left as it is");
    }

    #[test]
    fn the_file_can_say_what_the_guess_gets_wrong() {
        let chosen = BTreeMap::from([("auto".to_string(), "smart_approve".to_string()), ("plan".to_string(), "absent".to_string())]);
        let goose = ids(&["auto", "approve", "smart_approve", "chat"]);
        assert_eq!(pick(Autonomy::Auto, &goose, &chosen).as_deref(), Some("smart_approve"));
        assert_eq!(pick(Autonomy::Plan, &goose, &chosen), None, "a mode the agent does not have is not sent");
    }

    #[test]
    fn requests_are_answered_as_the_mode_says() {
        assert_eq!(answer(Autonomy::Auto, false, "execute"), Answer::Allow);
        assert_eq!(answer(Autonomy::Ask, false, "execute"), Answer::Ask);
        assert_eq!(answer(Autonomy::AcceptEdits, false, "edit"), Answer::Allow);
        assert_eq!(answer(Autonomy::AcceptEdits, false, "execute"), Answer::Ask);
        assert_eq!(answer(Autonomy::Plan, false, "edit"), Answer::Deny);
        assert_eq!(answer(Autonomy::Plan, false, "read"), Answer::Allow);
        assert_eq!(answer(Autonomy::Plan, false, "switch_mode"), Answer::Ask, "the plan card");
        assert_eq!(answer(Autonomy::Auto, true, "execute"), Answer::Deny, "an agent that only looks");
    }
}
