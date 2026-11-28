// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Agents of the Agent Client Protocol (ACP, <https://agentclientprotocol.com>):
//! one adapter for every agent that speaks it (OpenCode, goose, Gemini CLI,
//! Qwen Code, Grok Build, Kimi…). The agents are data ([`spec`]: the
//! `agents` list of `agents.json`), each an [`AcpAgent`] registered with
//! the built-in CLIs the first time the registry is asked in a process
//! ([`registered`]). The protocol is [`AcpProtocol`]; tool calls,
//! permission modes and the sign-in check are modules of their own.

mod goose;
mod modes;
mod probe;
mod protocol;
pub mod spec;
mod tools;
mod wire;

pub use protocol::AcpProtocol;
pub use spec::AgentSpec;

use super::{CliAdapter, Launch, Provider, SignIn};
use crate::{detect::Model, Autonomy, Config, Env};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, OnceLock, PoisonError},
};

/// What a session of an agent needs from its entry beyond its command.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    /// Its mode ids for NovaOS's modes, where the guess is wrong.
    pub modes: BTreeMap<String, String>,
    /// The method to `authenticate` with before a session.
    pub auth: Option<String>,
    /// What the user runs to sign in.
    pub login: Option<String>,
}

/// One ACP agent of `agents.json`.
pub struct AcpAgent {
    spec: AgentSpec,
    /// The entry's strings for the life of the process (the adapter's
    /// methods give `&'static str`): one agent's few words, once.
    id: &'static str,
    label: &'static str,
    program: &'static str,
    login: Option<&'static str>,
    install: Option<&'static str>,
    /// The last answer while it was «signed in»: asked again only when it
    /// was not ([`probe`]).
    probed: Mutex<Option<probe::Probed>>,
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

impl AcpAgent {
    pub fn new(spec: AgentSpec) -> Self {
        Self {
            id: leak(&spec.id),
            label: leak(spec.label()),
            program: leak(&spec.program()),
            login: spec.login.as_deref().map(leak),
            install: spec.install.as_deref().map(leak),
            spec,
            probed: Mutex::new(None),
        }
    }

    fn rules(&self) -> Rules {
        Rules { modes: self.spec.modes.clone(), auth: self.spec.auth.clone(), login: self.spec.login.clone() }
    }

    /// What the agent says now, or what it said while signed in.
    fn probe(&self, program: &Path) -> probe::Probed {
        let mut kept = self.probed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = kept.as_ref().filter(|p| p.sign_in.signed_in) {
            return p.clone();
        }
        let p = probe::ask(program, &self.spec);
        *kept = Some(p.clone());
        p
    }
}

impl CliAdapter for AcpAgent {
    fn id(&self) -> Provider {
        Provider::new(self.id)
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn program(&self) -> &'static str {
        self.program
    }

    fn launch(&self, config: &Config) -> Launch {
        let set = self.spec.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        Launch { protocol: Box::new(AcpProtocol::new(config, self.rules())), args: self.spec.args.clone(), env: Env { set, remove: Vec::new() } }
    }

    /// goose with NovaOS's tools: the door's grant NovaOS gave it before
    /// #1715 is taken back ([`goose`]) in the folder this very goose reads,
    /// or the start is refused. Without NovaOS's tools there is no door to
    /// grant, and nothing is read.
    fn prepare_launch(&self, config: &mut Config, env: &dyn Fn(&str) -> Option<String>) -> std::io::Result<()> {
        if !self.spec.is_goose() || !config.mcp.iter().any(|(name, _)| name == crate::tool_catalog::SERVER) {
            return Ok(());
        }
        // Another computer's goose keeps its file there: this one's is not it.
        if config.cwd.to_str().and_then(crate::remote::of).is_some() {
            return Err(std::io::Error::other(crate::words::agents::goose_door_remote(goose::DOOR).to_string()));
        }
        let var = |k: &str| self.spec.env.get(k).cloned().or_else(|| env(k));
        let Some(dir) = goose::config_dir(var) else {
            return Err(std::io::Error::other(crate::words::agents::goose_door_unchecked(goose::DOOR, "no HOME").to_string()));
        };
        let file = dir.join("permission.yaml");
        match goose::clean(&dir) {
            Ok(goose::Cleaned::Nothing) => Ok(()),
            Ok(goose::Cleaned::Removed) => {
                tracing::info!(dir = %dir.display(), "goose: NovaOS's old «always allow» of nova__call_tool removed (#1715)");
                Ok(())
            }
            Ok(goose::Cleaned::Unknown) => {
                Err(std::io::Error::other(crate::words::agents::goose_door_unknown(goose::DOOR, &file.display().to_string()).to_string()))
            }
            Err(e) => Err(std::io::Error::other(crate::words::agents::goose_door_unchecked(goose::DOOR, &format!("{}: {e}", file.display())).to_string())),
        }
    }

    fn sign_in(&self, program: &Path) -> SignIn {
        self.probe(program).sign_in
    }

    fn login_hint(&self) -> Option<&'static str> {
        self.login
    }

    fn install_hint(&self) -> Option<&'static str> {
        self.install
    }

    fn models(&self) -> Vec<Model> {
        let Some(program) = crate::detect::find(self.id()) else { return Vec::new() };
        self.probe(&program).models
    }

    fn modes(&self) -> &'static [Autonomy] {
        &modes::MODES
    }
}

/// The agents of `agents.json`, read once a process: the first time the
/// registry is asked ([`super::all`]), which in NovaOS's programs is at
/// their start (the service, the window, Settings). An entry whose id a
/// built-in CLI has is left out. Agents added to the file count from the
/// next start of each program.
pub fn registered() -> &'static [&'static dyn CliAdapter] {
    static AGENTS: OnceLock<Vec<&'static dyn CliAdapter>> = OnceLock::new();
    AGENTS.get_or_init(|| {
        let path = spec::path();
        let agents: Vec<&'static dyn CliAdapter> = spec::read(&path)
            .into_iter()
            .filter(|s| {
                let taken = super::BUILT_IN.iter().any(|a| a.id().as_str() == s.id);
                if taken {
                    tracing::warn!(id = s.id, "an ACP agent of agents.json has a built-in CLI's id: left out");
                }
                !taken
            })
            .map(|s| &*Box::leak(Box::new(AcpAgent::new(s))) as &'static dyn CliAdapter)
            .collect();
        if !agents.is_empty() {
            tracing::info!(agents = %agents.iter().map(|a| a.id().as_str()).collect::<Vec<_>>().join(", "), path = %path.display(), "ACP agents");
        }
        agents
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only for goose, in the folder its environment names (here a
    /// fixture of its own through `GOOSE_PATH_ROOT` of its entry).
    #[test]
    fn goose_loses_novas_old_door_grant_before_it_starts() {
        let root = std::env::temp_dir().join(format!("nova-goose-launch-{}", std::process::id()));
        let dir = root.join("config");
        std::fs::create_dir_all(&dir).unwrap();
        let old = "user:\n  always_allow:\n  - nova__call_tool\n  - developer__shell\n  ask_before: []\n  never_allow: []\n";
        std::fs::write(dir.join("permission.yaml"), old).unwrap();
        let env = BTreeMap::from([("GOOSE_PATH_ROOT".to_string(), root.to_string_lossy().into_owned())]);
        let mut config = Config::new(Provider::new("x"), "/w");
        config.mcp = vec![("nova".into(), "/x/nova-mcp".into())];
        let other = AcpAgent::new(AgentSpec { id: "opencode".into(), command: "opencode".into(), env: env.clone(), ..AgentSpec::default() });
        other.prepare_launch(&mut config, &|_| None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("permission.yaml")).unwrap(), old, "not goose: not touched");
        let goose = AcpAgent::new(AgentSpec { id: "my-goose".into(), command: "/opt/bin/goose".into(), env, ..AgentSpec::default() });
        goose.prepare_launch(&mut config, &|_| None).unwrap();
        let now = std::fs::read_to_string(dir.join("permission.yaml")).unwrap();
        assert_eq!(now, "user:\n  always_allow:\n  - developer__shell\n  ask_before: []\n  never_allow: []\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_entry_is_an_adapter_with_its_own_command_and_environment() {
        let spec = AgentSpec {
            id: "goose".into(),
            command: "goose".into(),
            args: vec!["acp".into()],
            env: BTreeMap::from([("GOOSE_PROVIDER".into(), "claude-code".into())]),
            login: Some("goose configure".into()),
            ..AgentSpec::default()
        };
        let agent = AcpAgent::new(spec);
        assert_eq!((agent.id().as_str(), agent.label(), agent.program(), agent.login_hint()), ("goose", "goose", "goose", Some("goose configure")));
        let launch = agent.launch(&Config::new(agent.id(), "/w"));
        assert_eq!(launch.args, ["acp"]);
        assert_eq!(launch.env.set, [("GOOSE_PROVIDER".to_string(), "claude-code".to_string())]);
        assert!(!agent.modes().contains(&Autonomy::Reviewed));
    }
}
