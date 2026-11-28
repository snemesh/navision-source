// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex on the user's own OpenAI-compatible server: a model provider of
//! its own (`-c model_providers.nova.*`, Responses API), its key in the
//! environment by name only.

use crate::{Endpoint, Env};

/// The variable Codex reads a profile's key from (`env_key`).
pub const KEY_VAR: &str = "NOVA_LLM_KEY";

/// Codex's arguments for this server: a model provider of its own.
pub fn args(e: &Endpoint) -> Vec<String> {
    let quote = |s: &str| serde_json::Value::from(s).to_string();
    let mut config = vec![
        format!("model_provider={}", quote("nova")),
        format!("model_providers.nova.name={}", quote("NovaOS profile")),
        format!("model_providers.nova.base_url={}", quote(&e.base_url)),
        // The only API Codex speaks to its providers since 0.16x.
        format!("model_providers.nova.wire_api={}", quote("responses")),
        // Not the tools of the user's ChatGPT account (its apps: Gmail,
        // GitHub, Linear…): they are that account's, and their schemas
        // were 160 000 tokens of a 289 000-token first request to a
        // 64 000-token server (2026-11-15).
        "features.apps=false".to_string(),
    ];
    if e.key.is_some() {
        config.push(format!("model_providers.nova.env_key={}", quote(KEY_VAR)));
    }
    config.into_iter().flat_map(|c| ["-c".to_string(), c]).collect()
}

/// Codex's environment for this server: the key, by the name its
/// provider reads.
pub fn env(e: &Endpoint) -> Env {
    let set = e.key.iter().map(|k| (KEY_VAR.to_string(), k.expose().to_string())).collect();
    Env { set, remove: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApiKind, Secret};

    fn endpoint(kind: ApiKind, key: Option<&str>) -> Endpoint {
        Endpoint { window: None, kind, base_url: "http://llm.local:4000".into(), model: Some("qwen3-coder".into()), key: key.map(Secret::new) }
    }

    #[test]
    fn codex_gets_a_provider_of_its_own_and_the_key_by_name_only() {
        let e = endpoint(ApiKind::OpenAi, Some("sk-456"));
        let given = args(&e);
        assert_eq!(given.iter().filter(|a| *a == "-c").count(), 6);
        assert!(given.contains(&"features.apps=false".to_string()), "no ChatGPT apps on another server");
        assert!(given.contains(&r#"model_provider="nova""#.to_string()));
        assert!(given.contains(&r#"model_providers.nova.base_url="http://llm.local:4000""#.to_string()));
        assert!(given.contains(&r#"model_providers.nova.env_key="NOVA_LLM_KEY""#.to_string()));
        assert!(given.contains(&r#"model_providers.nova.wire_api="responses""#.to_string()));
        assert!(!given.iter().any(|a| a.contains("sk-456")), "the key is never an argument");
        assert_eq!(env(&e).set, [("NOVA_LLM_KEY".to_string(), "sk-456".to_string())]);
        let keyless = endpoint(ApiKind::OpenAi, None);
        assert!(!args(&keyless).iter().any(|a| a.contains("env_key")) && env(&keyless).set.is_empty());
    }
}
