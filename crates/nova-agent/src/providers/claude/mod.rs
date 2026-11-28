// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code: `claude -p` with JSON lines both ways ([`ClaudeProtocol`]),
//! signed in with `claude auth login`, models by alias, a model server of
//! the Anthropic API through its environment ([`server`]).

mod bridge;
mod carry;
mod commands;
mod context;
mod control;
mod failed;
mod features;
mod grants;
mod jobs;
mod mcp;
mod models;
mod protocol;
mod quick;
mod said;
pub(crate) mod server;
mod skills;
mod subagents;
mod tool_result;
mod window;

pub use protocol::ClaudeProtocol;

use super::{CliAdapter, CliHome, Launch, Provider, SignIn};
use crate::{detect::Model, effort, ApiKind, Config, Env};
use serde_json::Value;
use std::{
    path::Path,
    process::Command,
};

pub const ID: Provider = Provider::new("claude");

/// Gives Claude Code its plan tools (`TaskCreate`, `TaskUpdate`).
pub const PLAN_VAR: &str = "CLAUDE_CODE_ENABLE_TODO_TOOLS";

/// Makes Claude Code in `-p` mode keep checkpoints of the files its tools
/// change, which `rewind_files` goes back to (the SDK's
/// `enableFileCheckpointing`).
pub const CHECKPOINTS_VAR: &str = "CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING";

/// How long Claude Code's Bash tool lets a command run: when the model
/// names no limit, and the most it may name. Its own (2 and 10 minutes)
/// kill an `apt upgrade` behind `nova-sudo`'s password dialog or a release
/// build mid-way; an agent's commands are real work. A hung one is still
/// seen: the chat says so after the hub's watchdog and «Стоп» ends it. A
/// value the service itself was given wins.
pub const BASH_LIMITS: [(&str, std::time::Duration); 2] =
    [("BASH_DEFAULT_TIMEOUT_MS", std::time::Duration::from_secs(30 * 60)), ("BASH_MAX_TIMEOUT_MS", std::time::Duration::from_secs(3 * 3600))];

/// Claude Code's global tool-search switch. A model server or an older
/// CLI can still receive every schema when NovaOS needs its own tools
/// ready from the start (#830).
pub const TOOL_SEARCH_VAR: &str = "ENABLE_TOOL_SEARCH";

/// The model of the subagents Claude Code starts (its Task tool), which a
/// project's subtasks role chooses. Claude Code 2.1.310 reads it; it has no
/// effort of subagents to set.
pub const SUBAGENT_VAR: &str = "CLAUDE_CODE_SUBAGENT_MODEL";

/// Its settings folder: caged agents get one of their own
/// (`CLAUDE_CONFIG_DIR`), linked to the user's login, settings, skills,
/// plugins and conversations.
const HOME: CliHome = CliHome {
    var: "CLAUDE_CONFIG_DIR",
    name: "claude-agent",
    user: ".claude",
    shared: &[".credentials.json", "settings.json", "CLAUDE.md", "skills", "agents", "commands", "plugins", "hooks", "projects"],
    own: &[],
};

pub struct Claude;

impl CliAdapter for Claude {
    fn id(&self) -> Provider {
        ID
    }

    fn label(&self) -> &'static str {
        "Claude"
    }

    fn program(&self) -> &'static str {
        "claude"
    }

    fn prepare_skills(&self, config: &mut Config) -> std::io::Result<()> {
        skills::prepare_cli(config)
    }

    fn prepare_launch(&self, config: &mut Config, _: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
        mcp::prepare_loading(config);
        Ok(())
    }

    fn launch(&self, config: &Config) -> Launch {
        // Also guard callers that have not adopted the preparation hook yet.
        let remote = skills::remote_config(config);
        let config = remote.as_ref().unwrap_or(config);
        let mut args = ClaudeProtocol::args(config);
        // Subagents' text, where this CLI forwards it.
        let program = config.program.clone().or_else(|| crate::detect::find(ID));
        if program.as_deref().is_some_and(features::forwards_subagent_text) {
            args.push(features::FORWARD_SUBAGENT_TEXT.into());
        }
        Launch { protocol: Box::new(ClaudeProtocol::of(config)), args, env: env(config) }
    }

    /// Behind its tool search, which its own server may not have.
    fn defers_tools(&self, config: &Config) -> bool {
        config.endpoint.is_none()
    }

    fn sign_in(&self, program: &Path) -> SignIn {
        ask(program, None)
    }

    fn sign_in_in(&self, program: &Path, folder: &Path) -> SignIn {
        ask(program, Some(folder))
    }

    fn login_hint(&self) -> Option<&'static str> {
        Some("claude auth login")
    }

    fn version(&self, program: &Path) -> Option<String> {
        super::update::version(program)
    }

    /// Its own updater (`claude update --help`): the way it was installed decides how.
    fn update_args(&self) -> Option<&'static [&'static str]> {
        Some(&["update"])
    }

    /// The native installer of <https://docs.claude.com/en/docs/claude-code/setup>.
    fn install_hint(&self) -> Option<&'static str> {
        Some("curl -fsSL https://claude.ai/install.sh | bash")
    }

    /// Its own list ([`models`]), which starts it for a moment.
    fn models(&self) -> Vec<Model> {
        models::catalog().models
    }

    fn catalog(&self) -> crate::detect::Catalog {
        models::catalog()
    }

    /// One list (`--effort`) for every model.
    fn efforts(&self) -> &'static [&'static str] {
        &effort::COMMON
    }

    fn fast_model(&self) -> Option<&'static str> {
        Some("haiku")
    }

    /// A model named with `[1m]` (`opus[1m]`) runs in a million tokens:
    /// the name asks for it. Others are known once a turn tells them.
    fn listed_window(&self, model: Option<&str>) -> Option<u64> {
        model.filter(|m| m.ends_with("[1m]")).map(|_| 1_000_000)
    }

    fn api(&self) -> Option<ApiKind> {
        Some(ApiKind::Anthropic)
    }

    fn home(&self) -> Option<CliHome> {
        Some(HOME)
    }

    /// Its sessions lie by folder: the session's file goes to the new one's.
    fn carry(&self, session: &str, to: &Path, home: &Path) -> bool {
        carry::carry(&home.join("projects"), session, to)
    }

    /// `--fork-session`: `--resume` copies the conversation.
    fn forks(&self) -> bool {
        true
    }

    /// `--append-system-prompt` is given on every launch, `--resume` too.
    fn renews_instructions(&self) -> bool {
        true
    }

    /// A user message with `priority: "next"` (tried on 2.1.318).
    fn steers(&self) -> bool {
        true
    }

    fn supports_review(&self) -> bool { true }

    /// Haiku with no tools, no MCP, no settings and no saved session.
    fn ask_once(&self, program: &Path, prompt: &str) -> Option<Command> {
        let mut claude = Command::new(program);
        claude
            .args(["-p", "--model", "haiku", "--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""])
            .args(["--output-format", "text"])
            .arg(prompt);
        Some(claude)
    }

    /// Haiku kept warm for the talk ([`quick`]); an OpenAI-kind server is Codex's.
    fn quick_voice(&self, spec: crate::quick::Spec) -> Option<Box<dyn crate::quick::QuickVoice>> {
        if spec.endpoint.as_ref().is_some_and(|e| e.kind != crate::ApiKind::Anthropic) {
            return None;
        }
        Some(Box::new(quick::Warm::new(spec)))
    }

    fn ask_once_on(&self, program: &Path, prompt: &str, endpoint: &crate::Endpoint) -> Option<Command> {
        // An OpenAI-kind server is Codex's, not Claude Code's.
        if endpoint.kind != crate::ApiKind::Anthropic {
            return None;
        }
        let mut claude = self.ask_once(program, prompt)?;
        // `haiku` is the profile's model there ([`server::env`]).
        let env = server::env(endpoint);
        for var in env.remove {
            claude.env_remove(var);
        }
        claude.envs(env.set);
        Some(claude)
    }
}

/// The CLI's environment beyond [`Config::env`]: the session's model
/// server, if it is an Anthropic one, its plan tools and its Bash limits.
pub(crate) fn env(config: &Config) -> Env {
    let mut env = config.endpoint_for(ID).map(server::env).unwrap_or_default();
    // Claude Code 2.1.310 in `-p` mode has no plan tools unless asked
    // for: with them the window shows the agent's plan (Event::Plan).
    if !config.read_only {
        env.set.push((PLAN_VAR.into(), "1".into()));
        env.set.push((CHECKPOINTS_VAR.into(), "true".into()));
    }
    if config.tools_up_front && !mcp::load_servers(config) {
        env.set.push((TOOL_SEARCH_VAR.into(), "false".into()));
    }
    if let Some(model) = config.subagent_model.as_deref().filter(|m| !m.is_empty()) {
        env.set.push((SUBAGENT_VAR.into(), model.into()));
    }
    // The window it works in, for its own compaction ([`window`]).
    if let Some(told) = &config.context {
        env.set.extend(window::env(told));
    }
    for (var, limit) in BASH_LIMITS {
        if std::env::var_os(var).is_none() && !config.env.iter().any(|(k, _)| k == var) {
            env.set.push((var.into(), limit.as_millis().to_string()));
        }
    }
    env
}

/// `claude auth status` prints JSON (and exits 1 when signed out).
/// `claude auth status`, in `folder` when given.
fn ask(program: &Path, folder: Option<&Path>) -> SignIn {
    let mut command = Command::new(program);
    command.args(["auth", "status"]);
    HOME.point(&mut command, folder);
    super::ask_sign_in(command, |_, out, _| signed_in(out))
}

fn signed_in(stdout: &str) -> SignIn {
    let v: Value = serde_json::from_str(stdout).unwrap_or_default();
    let signed_in = v["loggedIn"].as_bool().unwrap_or(false);
    let account = [v["subscriptionType"].as_str(), v["email"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    SignIn { signed_in, account: if signed_in { account } else { String::new() }, error: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subagents_run_the_model_chosen_for_them() {
        let mut config = Config::new(ID, "/tmp");
        assert!(!env(&config).set.iter().any(|(k, _)| k == SUBAGENT_VAR), "none chosen: its own");
        config.subagent_model = Some("sonnet".into());
        assert!(env(&config).set.contains(&(SUBAGENT_VAR.to_string(), "sonnet".to_string())));
    }

    #[test]
    fn tools_up_front_are_not_deferred_to_a_search() {
        let mut config = Config::new(ID, "/tmp");
        assert!(!env(&config).set.iter().any(|(k, _)| k == TOOL_SEARCH_VAR), "the CLI's own by default");
        config.tools_up_front = true;
        assert!(env(&config).set.contains(&(TOOL_SEARCH_VAR.to_string(), "false".to_string())));
    }

    #[test]
    fn status() {
        let json = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"me@example.com","subscriptionType":"max"}"#;
        assert_eq!(signed_in(json), SignIn { signed_in: true, account: "max · me@example.com".into(), error: None });
        assert_eq!(signed_in(r#"{"loggedIn":false,"authMethod":"none"}"#), SignIn::default());
        assert_eq!(signed_in("garbage"), SignIn::default());
    }

    #[test]
    fn the_bash_tool_lets_long_commands_run_unless_told_otherwise() {
        let config = Config::new(ID, "/tmp");
        let set = env(&config).set;
        for (var, limit) in BASH_LIMITS {
            if std::env::var_os(var).is_none() {
                assert!(set.contains(&(var.to_string(), limit.as_millis().to_string())), "{var}: {set:?}");
            }
        }
        let told = Config { env: vec![("BASH_MAX_TIMEOUT_MS".into(), "1000".into())], ..config };
        assert!(!env(&told).set.iter().any(|(k, _)| k == "BASH_MAX_TIMEOUT_MS"), "the service's own value wins");
    }

    #[test]
    fn a_name_is_asked_of_haiku_with_nothing_of_the_user() {
        let c = Claude.ask_once(Path::new("/bin/claude"), "назови").unwrap();
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(args.join(" ").contains("--model haiku --tools  --no-session-persistence"), "{args:?}");
        assert_eq!(args.last().map(String::as_str), Some("назови"));
    }
}
