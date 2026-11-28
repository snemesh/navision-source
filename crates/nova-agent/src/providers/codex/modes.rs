// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's permission modes in Codex's terms: an approval policy, a
//! sandbox and who reviews approvals (Codex 0.164's app-server schema,
//! `codex app-server generate-json-schema`). A thread starts with them
//! (`thread/start`), and `turn/start` may change all three "for this turn
//! and subsequent turns": a new mode applies from the next message, with
//! no restart.
//!
//! Codex has no plan mode in its app-server's `turn/start` (its TUI's
//! collaboration mode is not there in 0.164) and no plan handed over for
//! approval: «План» is a read-only sandbox in which the agent can only
//! look and answer with a plan. «Авто» is Codex's own `auto_review`: a
//! subagent of Codex reviews each approval instead of the user.

use crate::Autonomy;
use serde_json::{json, Value};

/// Where in the caged agents' `CODEX_HOME` the reading rules go.
pub(super) const READ_RULES_FILE: &str = "rules/nova-read.rules";

/// Codex's command rules for caged agents: the commands that only read run
/// without asking under `untrusted` ([`policy`]), a compound `a; b` too
/// when each part is one. Rules match a command's first words, so a
/// command that also writes or runs by a flag (`find -delete`, `sed -n w`,
/// `git log --output`) is not here. `rg --pre` can run a program: kept for
/// searching, the cage still bounds it. Checked with Codex 0.164 in a
/// sandbox (#840).
pub(super) const READ_RULES: &str = r#"# NovaOS: commands that only read run without asking (crates/nova-agent, codex/modes.rs).
prefix_rule(pattern=["cat"], decision="allow")
prefix_rule(pattern=["ls"], decision="allow")
prefix_rule(pattern=["head"], decision="allow")
prefix_rule(pattern=["tail"], decision="allow")
prefix_rule(pattern=["wc"], decision="allow")
prefix_rule(pattern=["nl"], decision="allow")
prefix_rule(pattern=["pwd"], decision="allow")
prefix_rule(pattern=["stat"], decision="allow")
prefix_rule(pattern=["grep"], decision="allow")
prefix_rule(pattern=["rg"], decision="allow")
prefix_rule(pattern=["git", "status"], decision="allow")
"#;

/// How Codex runs in a mode: (`approvalPolicy`, `sandbox` of a thread,
/// `approvalsReviewer`). `caged`: its CLI runs in NovaOS's cage
/// (`Config::wrap`). There Codex's own sandbox cannot start: its
/// bubblewrap cannot make a user namespace inside the cage, and its
/// Landlock fallback still wants bubblewrap for the app-server's sockets
/// (#840), so every sandboxed command failed and Codex asked to run it
/// outside, a plain read in «План» too. In the cage it runs unsandboxed,
/// the cage bounding it, and the modes that ask ask through `untrusted`:
/// in 0.164 it asks before every command and edit, but for the reading
/// commands of [`READ_RULES`] («План»: the user may refuse; «Авто»:
/// Codex's reviewer answers). `on-request` or a granular policy would let
/// a write through unasked in a sandbox of full access. An agent that
/// only looks keeps its read-only sandbox: it runs nothing.
pub(super) fn policy(mode: Autonomy, read_only: bool, caged: bool) -> (&'static str, &'static str, &'static str) {
    match mode {
        _ if read_only => ("never", "read-only", "user"),
        // Inside the cage, as Claude's autonomous mode: nothing asked.
        Autonomy::Auto => ("never", "danger-full-access", "user"),
        Autonomy::Reviewed if caged => ("untrusted", "danger-full-access", "auto_review"),
        _ if caged => ("untrusted", "danger-full-access", "user"),
        Autonomy::Ask => ("untrusted", "workspace-write", "user"),
        Autonomy::AcceptEdits => ("on-request", "workspace-write", "user"),
        Autonomy::Plan => ("on-request", "read-only", "user"),
        Autonomy::Reviewed => ("on-request", "workspace-write", "auto_review"),
    }
}

/// `approvalPolicy` as Codex takes it. `never` is spelt as a granular
/// policy that still rejects everything Codex itself would ask (its
/// sandbox, its rules) but passes an MCP server's own question on
/// (`mcp_elicitations`): under plain `never` Codex 0.164 declines such a
/// question itself within milliseconds, and a server that wants the
/// person's yes (`tg` before it sends from their account) is refused with
/// no card ever shown — the dispatcher's «не подтверждено», 2026-11-14.
/// The question is not Codex's approval: no mode answers it
/// ([`crate::elicit`]). A granular policy needs `experimentalApi`
/// ([`capabilities`]). With it Codex also asks before each MCP tool it
/// would have run or refused under `never`: [`unasked`] answers that as
/// `never` did.
pub(super) fn approval(policy: &str) -> Value {
    match policy {
        "never" => json!({ "granular": { "sandbox_approval": false, "rules": false, "mcp_elicitations": true } }),
        other => json!(other),
    }
}

/// `initialize`'s capabilities: Codex 0.164 takes a granular approval
/// policy ([`approval`]) only from a client that says so.
pub(super) fn capabilities() -> Value {
    json!({ "experimentalApi": true })
}

/// What plain `never` did with an MCP tool Codex wants approved, for the
/// modes that ask nothing ([`approval`]): `Some(true)` run it (full
/// access: Codex ran it unasked), `Some(false)` refuse it (an agent that
/// only looks: «MCP tool call requires approval, but approval policy is
/// never»). `None`: the mode asks the user.
pub(super) fn unasked(mode: Autonomy, read_only: bool, caged: bool) -> Option<bool> {
    (policy(mode, read_only, caged).0 == "never").then_some(!read_only)
}

/// The overrides of a `turn/start` that switches to `mode`.
pub(super) fn turn_overrides(mode: Autonomy, read_only: bool, caged: bool) -> Value {
    let (approval, sandbox, reviewer) = policy(mode, read_only, caged);
    let sandbox = match sandbox {
        "read-only" => json!({ "type": "readOnly" }),
        "danger-full-access" => json!({ "type": "dangerFullAccess" }),
        _ => json!({ "type": "workspaceWrite" }),
    };
    json!({ "approvalPolicy": self::approval(approval), "sandboxPolicy": sandbox, "approvalsReviewer": reviewer })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_has_a_policy_and_looking_only_never_writes() {
        for mode in Autonomy::ALL {
            assert_eq!(policy(mode, true, false), ("never", "read-only", "user"));
            assert_eq!(policy(mode, true, true), ("never", "read-only", "user"));
            let o = turn_overrides(mode, false, false);
            assert!(!o["approvalPolicy"].is_null() && o["sandboxPolicy"]["type"].is_string(), "{mode:?}");
        }
        assert_eq!(turn_overrides(Autonomy::Plan, false, false)["sandboxPolicy"]["type"], "readOnly");
        assert_eq!(turn_overrides(Autonomy::Reviewed, false, false)["approvalsReviewer"], "auto_review");
        assert_eq!(turn_overrides(Autonomy::Ask, false, false)["approvalPolicy"], "untrusted");
    }

    #[test]
    fn asking_nothing_still_passes_a_servers_own_question_on() {
        // Plain `never` made Codex decline `tg`'s «Отправить?» itself, no card shown.
        let quiet = json!({ "granular": { "sandbox_approval": false, "rules": false, "mcp_elicitations": true } });
        assert_eq!(turn_overrides(Autonomy::Auto, false, false)["approvalPolicy"], quiet);
        assert_eq!(turn_overrides(Autonomy::Ask, true, false)["approvalPolicy"], quiet, "an agent that only looks");
        assert_eq!(capabilities()["experimentalApi"], true, "Codex takes a granular policy only with it");
        // Codex's own «run this MCP tool?» is answered as `never` answered it.
        assert_eq!(unasked(Autonomy::Auto, false, false), Some(true));
        assert_eq!(unasked(Autonomy::Auto, true, false), Some(false));
        assert_eq!(unasked(Autonomy::Ask, false, false), None);
        assert_eq!(unasked(Autonomy::Reviewed, false, true), None);
    }

    #[test]
    fn reading_rules_allow_no_command_that_writes_by_a_flag() {
        let allowed: Vec<&str> = READ_RULES.lines().filter_map(|l| l.strip_prefix("prefix_rule(pattern=[\"")).map(|l| l.split('"').next().unwrap()).collect();
        assert!(allowed.contains(&"cat") && allowed.contains(&"rg"), "{allowed:?}");
        for writes in ["find", "sed", "awk", "tee", "cp", "mv", "rm", "sh", "bash", "python3", "sudo", "xargs"] {
            assert!(!allowed.contains(&writes), "{writes}: a prefix rule would let it write or run anything");
        }
        let git: Vec<&str> = READ_RULES.lines().filter(|l| l.contains(r#"["git""#)).collect();
        assert_eq!(git, [r#"prefix_rule(pattern=["git", "status"], decision="allow")"#], "git log/diff/show --output writes");
        assert!(READ_RULES.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).all(|l| l.ends_with(r#"decision="allow")"#)));
    }

    #[test]
    fn in_the_cage_its_own_sandbox_is_not_started_and_the_modes_still_ask() {
        for mode in Autonomy::ALL {
            let (approval, sandbox, _) = policy(mode, false, true);
            assert_eq!(sandbox, "danger-full-access", "{mode:?}: Codex's sandbox cannot start in the cage (#840)");
            assert_eq!(approval, if mode == Autonomy::Auto { "never" } else { "untrusted" }, "{mode:?}");
        }
        assert_eq!(policy(Autonomy::Reviewed, false, true).2, "auto_review", "a model still answers for the user");
        assert_eq!(turn_overrides(Autonomy::Plan, false, true)["sandboxPolicy"]["type"], "dangerFullAccess");
        assert_eq!(policy(Autonomy::Plan, false, false), ("on-request", "read-only", "user"), "uncaged: its own sandbox, as before");
    }
}
