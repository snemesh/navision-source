// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code on the user's own Anthropic-compatible server: the address,
//! key and model go to its environment (`ANTHROPIC_BASE_URL`,
//! `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_MODEL`), never into arguments.

use crate::{Endpoint, Env, Secret};

/// Credentials Claude Code would rather use than `ANTHROPIC_AUTH_TOKEN`:
/// none of them may reach someone else's server.
const CREDENTIALS: [&str; 8] = [
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_SDK_HAS_HOST_AUTH_REFRESH",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "ANTHROPIC_CUSTOM_HEADERS",
];

/// Stands in for a missing key, so Claude Code never falls back to the
/// user's claude.ai login and sends it to this server.
const NO_KEY: &str = "nova-no-key";

/// The profile's server and key in Claude Code's environment: emptied for
/// the MCP servers it starts (`nova-mcp` needs neither). Its Bash commands
/// still inherit them; Claude Code's own scrubbing
/// (`CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`) needs bubblewrap and forces the
/// permission mode, so it is not used.
pub(crate) const SERVER_VARS: [&str; 3] = ["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL"];

/// Claude Code's arguments for this server: the user's own settings
/// (`~/.claude/settings.json`) are not read, so their `env` cannot
/// send the session to another server or with another key. The
/// project's settings still apply.
pub fn args(_: &Endpoint) -> Vec<String> {
    vec!["--setting-sources".into(), "project,local".into()]
}

/// Claude Code's environment for this server.
pub fn env(e: &Endpoint) -> Env {
    let mut set = vec![
        ("ANTHROPIC_BASE_URL".to_string(), e.base_url.clone()),
        ("ANTHROPIC_AUTH_TOKEN".to_string(), e.key.as_ref().map_or(NO_KEY, Secret::expose).to_string()),
        // No telemetry, update checks or other side requests: the server
        // is the user's own and may answer one request at a time, which a
        // side request would take from the task (a local model does).
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".to_string(), "1".to_string()),
    ];
    if let Some(model) = &e.model {
        // The main model and the small one for background work: the
        // server may know no Claude model names.
        set.push(("ANTHROPIC_MODEL".into(), model.clone()));
        set.push(("ANTHROPIC_DEFAULT_HAIKU_MODEL".into(), model.clone()));
    }
    Env { set, remove: CREDENTIALS.to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApiKind;

    fn endpoint(kind: ApiKind, key: Option<&str>) -> Endpoint {
        Endpoint { window: None, kind, base_url: "http://llm.local:4000".into(), model: Some("qwen3-coder".into()), key: key.map(Secret::new) }
    }

    #[test]
    fn claude_gets_the_server_and_key_in_its_environment_and_loses_other_credentials() {
        let got = env(&endpoint(ApiKind::Anthropic, Some("sk-123")));
        let get = |k: &str| got.set.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("ANTHROPIC_BASE_URL"), Some("http://llm.local:4000"));
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("sk-123"));
        assert_eq!(get("ANTHROPIC_MODEL"), Some("qwen3-coder"));
        assert_eq!(get("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"), Some("1"), "no side requests to a server that may take one at a time");
        assert!(got.remove.contains(&"ANTHROPIC_API_KEY") && got.remove.contains(&"CLAUDE_CODE_OAUTH_TOKEN"));
        let keyless = env(&Endpoint { model: None, ..endpoint(ApiKind::Anthropic, None) });
        assert!(keyless.set.contains(&("ANTHROPIC_AUTH_TOKEN".into(), NO_KEY.into())), "never the user's own login");
        assert!(!keyless.set.iter().any(|(k, _)| k == "ANTHROPIC_MODEL"));
    }
}
