// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Restarting the user's NovaOS ([`nova_ipc::Request::Restart`]): at once,
//! or by itself once no agent of nova-agentd works — the way to pick up a
//! new build without cutting off agents mid-turn. Always the user's
//! desktop: «Стол агента» and «Стенд» are not restarted this way.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect_user, nova};
use nova_ipc::RestartAct;
use serde_json::Value;

pub struct Restart;

impl ToolSet for Restart {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new(
            "restart_novaos",
            "Restart NovaOS, the user's desktop, as its power menu does. \"when_idle\" (the default) waits until no agent of nova-agentd works — yours included, so it happens after your turn — and the user is not in the middle of a gesture, dictation, voice conversation or screenshot; \"now\" restarts at once; \"cancel\" calls a pending restart off; \"status\" only tells. Windows of apps close; terminals and nova-agentd's sessions go on. Claude Desktop's local sessions stop: the answer counts them.",
        )
        .optional("act", "string", "when_idle (default), now, cancel or status")
        .json()]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        if name != "restart_novaos" {
            return None;
        }
        Some(act(&Args(args)).and_then(restart).map(|t| vec![text(t)]))
    }
}

/// What the call asks for, before the compositor is asked anything.
fn act(a: &Args) -> Result<RestartAct, String> {
    match a.0.get("act").and_then(Value::as_str).unwrap_or("when_idle") {
        "when_idle" => Ok(RestartAct::WhenIdle),
        "now" => Ok(RestartAct::Now),
        "cancel" => Ok(RestartAct::Cancel),
        "status" => Ok(RestartAct::Status),
        other => Err(format!("act is when_idle, now, cancel or status, not {other}")),
    }
}

fn restart(act: RestartAct) -> Result<String, String> {
    let local = nova_agent::local::count();
    let info = connect_user()?.restart(act).map_err(nova)?;
    Ok(info.describe(local))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_waits_unless_told_otherwise() {
        assert_eq!(act(&Args(&json!({}))), Ok(RestartAct::WhenIdle));
        assert_eq!(act(&Args(&json!({ "act": "now" }))), Ok(RestartAct::Now));
        assert_eq!(act(&Args(&json!({ "act": "status" }))), Ok(RestartAct::Status));
        assert!(act(&Args(&json!({ "act": "soon" }))).is_err());
        assert!(Restart.call("restart_novaos", &json!({ "act": "soon" })).unwrap().is_err(), "refused before connecting");
        assert!(Restart.call("windows", &json!({})).is_none());
    }
}
