// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Asking an ACP agent who it is signed in as and what it offers. ACP has
//! no «status» call: an agent says it needs a sign-in only when a session
//! is opened (`-32000`, or an error of its own: goose with no provider). So
//! the agent is started for a moment and asked, in one go, `initialize`,
//! `authenticate` if its entry names a method, and `session/new` in a
//! folder of NovaOS's own; the session's config gives the models and
//! efforts. The agent is killed once it has answered.
//!
//! An agent keeps the session it opened (goose and OpenCode list it): the
//! adapter asks once per process while the answer is «signed in»
//! ([`super::AcpAgent`]), so a session is left per start of NovaOS, not
//! per opening of Settings.

use super::spec::AgentSpec;
use crate::{detect::Model, providers::SignIn};
use serde_json::{json, Value};
use std::{path::Path, process::Command};

/// What the agent said.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Probed {
    pub sign_in: SignIn,
    pub models: Vec<Model>,
}

/// The folder sessions are opened in when asking:
/// `$XDG_CACHE_HOME/nova/acp-probe`.
fn folder() -> std::path::PathBuf {
    nova_paths::xdg::cache_home().join("nova").join("acp-probe")
}

/// Ask the agent `spec` at `program`, waiting [`super::super::STATUS_WAIT`]
/// at most: it is a question of the same kind (measured here: OpenCode
/// answers all three in 0.5 s, goose in 0.2 s), and Settings shows an agent
/// that does not answer as such.
pub fn ask(program: &Path, spec: &AgentSpec) -> Probed {
    let dir = folder();
    if let Err(err) = std::fs::create_dir_all(&dir) {
        return failed(format!("{}: {err}", dir.display()));
    }
    let mut lines = vec![json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": 1,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "nova-agent", "title": "NovaOS", "version": env!("CARGO_PKG_VERSION") },
    } })];
    if let Some(method) = &spec.auth {
        lines.push(json!({ "jsonrpc": "2.0", "id": 2, "method": "authenticate", "params": { "methodId": method } }));
    }
    lines.push(json!({ "jsonrpc": "2.0", "id": 3, "method": "session/new", "params": { "cwd": dir, "mcpServers": [] } }));
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut command = Command::new(program);
    command.args(&spec.args).envs(&spec.env).current_dir(&dir);
    let mut hello = Value::Null;
    let picked = nova_child::probe::ask(command, input.as_bytes(), false, crate::providers::STATUS_WAIT, |line| {
        let Ok(msg) = serde_json::from_str::<Value>(line) else { return false };
        if msg["id"] == 1 {
            hello = msg;
            return false;
        }
        msg["id"] == 3
    });
    match picked {
        Ok(line) => read(&hello, &serde_json::from_str(&line).unwrap_or_default()),
        Err(err) => {
            tracing::warn!(agent = spec.id, %err, "an ACP agent did not answer who is signed in");
            failed(err.to_string())
        }
    }
}

fn failed(error: String) -> Probed {
    Probed { sign_in: SignIn { error: Some(error), ..SignIn::default() }, models: Vec::new() }
}

/// The answers to `initialize` (`hello`) and `session/new` (`session`).
fn read(hello: &Value, session: &Value) -> Probed {
    if let Some(err) = session.get("error").filter(|e| !e.is_null()) {
        // Not signed in, or set up wrong (goose without a provider): either
        // way the user has to do something before it runs.
        tracing::info!(%err, "an ACP agent does not open a session");
        return Probed::default();
    }
    let r = &session["result"];
    let info = &hello["result"]["agentInfo"];
    let name = info["title"].as_str().or(info["name"].as_str()).unwrap_or("");
    let models = super::wire::listed_models(r);
    let account = match (name, models.first()) {
        ("", None) => String::new(),
        (name, None) => name.to_string(),
        ("", Some((_, model))) => model.clone(),
        (name, Some((_, model))) => format!("{name} · {model}"),
    };
    let efforts = super::wire::listed_efforts(r);
    let models = models.into_iter().map(|(id, label)| Model { id, label, efforts: efforts.clone() }).collect();
    Probed { sign_in: SignIn { signed_in: true, account, error: None }, models }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_says_signed_in_and_its_models() {
        let hello = json!({ "result": { "agentInfo": { "name": "OpenCode", "version": "1.19.4" } } });
        let session = json!({ "result": { "sessionId": "s", "configOptions": [
            { "id": "model", "category": "model", "type": "select", "currentValue": "b", "options": [{ "value": "a", "name": "A" }, { "value": "b", "name": "B" }] },
            { "id": "effort", "category": "thought_level", "type": "select", "currentValue": "low", "options": [{ "value": "low", "name": "Low" }, { "value": "high", "name": "High" }] }
        ] } });
        let p = read(&hello, &session);
        assert_eq!(p.sign_in, SignIn { signed_in: true, account: "OpenCode · B".into(), error: None });
        assert_eq!(p.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["b", "a"], "the current first");
        assert_eq!(p.models[0].efforts, ["low", "high"]);
        let older = json!({ "result": { "sessionId": "s", "models": { "currentModelId": "m2", "availableModels": [{ "modelId": "m1", "name": "One" }, { "modelId": "m2" }] } } });
        assert_eq!(read(&Value::Null, &older).models.iter().map(|m| (m.id.as_str(), m.label.as_str())).collect::<Vec<_>>(), [("m2", "m2"), ("m1", "One")]);
    }

    #[test]
    fn an_error_opening_a_session_is_not_signed_in() {
        let auth = json!({ "error": { "code": -32000, "message": "Authentication required" } });
        assert_eq!(read(&Value::Null, &auth), Probed::default());
        let goose = json!({ "error": { "code": -32603, "message": "Internal error", "data": "Failed to resolve provider" } });
        assert!(!read(&Value::Null, &goose).sign_in.signed_in);
    }

    #[test]
    fn a_fake_agent_is_asked_as_a_real_one() {
        let dir = std::env::temp_dir().join(format!("nova-acp-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let agent = dir.join("agent");
        // Answers initialize and session/new, line by line, as a real one.
        let script = r#"#!/bin/sh
while read -r line; do
  case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}' ;;
    *'"session/new"'*) echo '{"jsonrpc":"2.0","id":3,"result":{"sessionId":"x","models":{"currentModelId":"m","availableModels":[{"modelId":"m","name":"M"}]}}}' ;;
  esac
done
"#;
        std::fs::write(&agent, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
        let spec = AgentSpec { id: "fake".into(), command: agent.to_string_lossy().into(), ..AgentSpec::default() };
        let mut p = ask(&agent, &spec);
        for _ in 0..50 {
            // Another test's fork may hold the new script open (ETXTBSY).
            if !p.sign_in.error.as_deref().is_some_and(|e| e.contains("busy")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            p = ask(&agent, &spec);
        }
        assert_eq!(p.sign_in, SignIn { signed_in: true, account: "fake · M".into(), error: None });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
