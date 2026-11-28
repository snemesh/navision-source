// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex's quick voice ([`crate::quick`]): `codex exec` for each phrase on
//! its fast model, the lowest effort it takes (`low`), read-only, with no
//! saved session; the prompt on stdin, the answer its last agent message
//! of `--json`. Codex adds its own instructions (~18 thousand tokens, most
//! cached), so a phrase takes 2.6–3.8 s (measured 13.11.2026): slower than
//! Claude Code's warm Haiku, there for whom Codex is the only subscription.

use crate::quick::{QuickVoice, Spec};
use serde_json::Value;
use std::process::Command;

pub(super) struct Once {
    spec: Spec,
}

impl Once {
    pub(super) fn new(spec: Spec) -> Once {
        Once { spec }
    }

    fn command(&self) -> Command {
        let s = &self.spec;
        let mut codex = Command::new(&s.program);
        codex.args(["exec", "--json", "--skip-git-repo-check", "--ephemeral", "-s", "read-only", "--color", "never"]);
        let model = match &s.endpoint {
            Some(endpoint) => endpoint.model.as_deref(),
            None => s.model.as_deref().or_else(|| super::ID.adapter().and_then(|a| a.fast_model())),
        };
        if let Some(model) = model {
            codex.args(["-m", model]);
        }
        codex.args(["-c", &format!("model_reasoning_effort=\"{}\"", s.effort.as_deref().unwrap_or("low"))]);
        if let Some(endpoint) = &s.endpoint {
            codex.args(super::server::args(endpoint));
            let env = super::server::env(endpoint);
            for var in env.remove {
                codex.env_remove(var);
            }
            codex.envs(env.set);
        }
        if let Some((var, folder)) = &s.login {
            codex.env(var, folder);
        }
        codex.arg("-").current_dir(std::env::temp_dir());
        codex
    }
}

impl QuickVoice for Once {
    fn phrase(&mut self, prompt: &str) -> Result<String, String> {
        let input = format!("{}\n\n{prompt}\n", self.spec.system());
        let line = nova_child::probe::ask(self.command(), input.as_bytes(), true, self.spec.wait(), said).map_err(|e| format!("codex: {e}"))?;
        let v: Value = serde_json::from_str(&line).map_err(|e| format!("codex: {e}"))?;
        Ok(v["item"]["text"].as_str().unwrap_or_default().to_string())
    }
}

/// Whether a line of `codex exec --json` is its agent's message, done.
fn said(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|v| v["type"] == "item.completed" && v["item"]["type"] == "agent_message")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_the_agents_message_on_its_fast_model_with_low_effort() {
        assert!(said(r#"{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"Уточняю, какую сборку взять."}}"#));
        assert!(!said(r#"{"type":"item.started","item":{"type":"agent_message","text":""}}"#));
        assert!(!said(r#"{"type":"turn.completed","usage":{}}"#));
        let args: Vec<String> = Once::new(Spec { program: "codex".into(), ..Spec::default() }).command().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let fast = super::super::ID.adapter().and_then(|a| a.fast_model()).unwrap();
        assert!(args.windows(2).any(|w| w[0] == "-m" && w[1] == fast), "{args:?}");
        assert!(args.contains(&"model_reasoning_effort=\"low\"".to_string()) && args.contains(&"--ephemeral".to_string()) && args.last().map(String::as_str) == Some("-"));
    }
}
