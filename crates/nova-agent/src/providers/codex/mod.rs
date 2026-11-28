// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex: `codex app-server`, JSON-RPC 2.0 by lines ([`CodexProtocol`]),
//! signed in with `codex login`, models and their efforts from
//! `model/list` ([`models`]), a model server of the OpenAI API as a model
//! provider of its own ([`server`]).

mod collab;
mod models;
mod modes;
mod protocol;
mod quick;
mod steer;
mod window;
pub(crate) mod server;

pub use protocol::CodexProtocol;

use super::{CliAdapter, CliHome, Launch, Provider, SignIn};
use crate::{detect::Model, effort, ApiKind, Config, Env};
use std::{
    path::Path,
    process::Command,
};

pub const ID: Provider = Provider::new("codex");

/// Its settings folder (`CODEX_HOME`): caged agents keep their databases
/// in one of their own and share the login, settings and sessions — the
/// archived ones too, so a thread archived on either side stays in the
/// user's folder (0.164 resumes from `sessions` and refuses an archived
/// one; neither is found in a folder of the agent's own, #1130). Its
/// command rules are their own ([`modes::READ_RULES`]): the user's
/// `~/.codex/rules` holds what the user once let run without asking
/// (`sudo apt-get install …`), which a caged agent must not inherit.
const HOME: CliHome = CliHome {
    var: "CODEX_HOME",
    name: "codex-agent",
    user: ".codex",
    shared: &["auth.json", "config.toml", "AGENTS.md", "sessions", "archived_sessions", "skills", "plugins"],
    own: &[(modes::READ_RULES_FILE, modes::READ_RULES)],
};

pub struct Codex;

/// `codex login status`, in `folder` when given.
fn ask(program: &Path, folder: Option<&Path>) -> SignIn {
    let mut command = Command::new(program);
    command.args(["login", "status"]);
    HOME.point(&mut command, folder);
    super::ask_sign_in(command, |ok, out, err| signed_in(ok, &format!("{out}{err}")))
}

impl CliAdapter for Codex {
    fn id(&self) -> Provider {
        ID
    }

    fn label(&self) -> &'static str {
        "Codex"
    }

    fn program(&self) -> &'static str {
        "codex"
    }

    fn launch(&self, config: &Config) -> Launch {
        Launch { protocol: Box::new(CodexProtocol::new(config)), args: CodexProtocol::args(config), env: env(config) }
    }

    /// OpenAI's servers keep its MCP namespaces aside; the user's own
    /// server reads every schema of them.
    fn defers_tools(&self, config: &Config) -> bool {
        config.endpoint.is_none()
    }

    /// Codex prints its status to stderr.
    fn sign_in(&self, program: &Path) -> SignIn {
        ask(program, None)
    }

    fn sign_in_in(&self, program: &Path, folder: &Path) -> SignIn {
        ask(program, Some(folder))
    }

    fn login_hint(&self) -> Option<&'static str> {
        Some("codex login")
    }

    fn version(&self, program: &Path) -> Option<String> {
        super::update::version(program)
    }

    /// Its own updater (`codex update --help`): the way it was installed decides how.
    fn update_args(&self) -> Option<&'static [&'static str]> {
        Some(&["update"])
    }

    /// `turn/steer` on the running turn.
    fn steers(&self) -> bool {
        true
    }

    /// The standalone installer of <https://github.com/openai/codex> (to `~/.local/bin`): no npm needed.
    fn install_hint(&self) -> Option<&'static str> {
        Some("curl -fsSL https://chatgpt.com/codex/install.sh | sh")
    }

    /// Its own list, which starts it for a moment.
    fn models(&self) -> Vec<Model> {
        models::list().unwrap_or_default()
    }

    /// Codex 0.164's models all take these (some `ultra` beyond them); a
    /// model lists its own.
    fn efforts(&self) -> &'static [&'static str] {
        &effort::COMMON
    }

    /// Codex 0.164's «fast and affordable» model (`model/list`).
    fn fast_model(&self) -> Option<&'static str> {
        Some("gpt-6-luna")
    }

    /// Codex's own list of models, `models_cache.json` of its folder: each
    /// model's `context_window` (its default model is not named there).
    fn listed_window(&self, model: Option<&str>) -> Option<u64> {
        let model = model.filter(|m| !m.is_empty())?;
        let folder = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| nova_paths::xdg::home().join(".codex"));
        crate::window::known::codex_listed(&std::fs::read_to_string(folder.join("models_cache.json")).ok()?, model)
    }

    /// Its fast model, a run per phrase ([`quick`]); an Anthropic-kind server is Claude Code's.
    fn quick_voice(&self, spec: crate::quick::Spec) -> Option<Box<dyn crate::quick::QuickVoice>> {
        if spec.endpoint.as_ref().is_some_and(|e| e.kind != ApiKind::OpenAi) {
            return None;
        }
        Some(Box::new(quick::Once::new(spec)))
    }

    fn api(&self) -> Option<ApiKind> {
        Some(ApiKind::OpenAi)
    }

    fn home(&self) -> Option<CliHome> {
        Some(HOME)
    }

    /// A thread is Codex's by its id, not by a folder: `thread/resume`
    /// goes on with it in any folder it is given.
    fn carry(&self, session: &str, to: &std::path::Path, home: &std::path::Path) -> bool {
        let _ = (session, to, home);
        true
    }
}

/// The CLI's environment beyond [`Config::env`]: the key of the session's
/// model server, if it is an OpenAI one.
pub(crate) fn env(config: &Config) -> Env {
    config.endpoint_for(ID).map(server::env).unwrap_or_default()
}

/// `codex login status`: «Logged in using ChatGPT», or «Not logged in» and exit 1.
fn signed_in(success: bool, out: &str) -> SignIn {
    let line = out.lines().find(|l| l.starts_with("Logged in")).unwrap_or("");
    let signed_in = success && !line.is_empty();
    SignIn { signed_in, account: line.trim_start_matches("Logged in using ").trim().to_string(), error: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status() {
        assert_eq!(signed_in(true, "Logged in using ChatGPT\n"), SignIn { signed_in: true, account: "ChatGPT".into(), error: None });
        assert_eq!(signed_in(false, "Not logged in\n"), SignIn::default());
    }

    #[test]
    fn its_environment_is_only_a_profiles_key() {
        assert!(env(&Config::new(ID, "/tmp")).set.is_empty(), "Codex has its own limits");
    }
}
