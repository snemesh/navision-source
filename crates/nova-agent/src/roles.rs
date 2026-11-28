// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Settings → Помощник chose: the CLI of new chats ([`Choice`]), the
//! model of chats, of the voice of NovaOS, of the dispatchers (the system's
//! and each project's; the voice's when none is chosen) and of the tasks
//! they start, and the effort of each, one per CLI each; whether «Охрана»
//! watches the agents ([`RoleModels::guard_off`]); the language Помощник
//! speaks ([`RoleModels::lang`]); the agent of each role and its fallback
//! ([`RoleModels::agents`]), the model of subagents and of chats' names,
//! and the quick voice's ([`RoleModels::quick`]).
//! The compositor
//! keeps them in its `settings.json` (the models under [`KEY`]); the
//! service reads them as each agent starts, so a choice applies from the
//! next one.

use crate::{providers, Provider};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Where `settings.json` keeps the choice.
pub const KEY: &str = "role_models";

/// The voice's model when none is chosen: a fast one, for speech; `None`:
/// the CLI has none to name, its default runs.
pub fn fast_model(provider: Provider) -> Option<&'static str> {
    provider.adapter().and_then(|a| a.fast_model())
}

/// A model (or effort) of each CLI, by its id; none: what that role runs
/// when nothing is chosen. Written as `{"claude": "opus"}`, as before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, Option<String>>", into = "BTreeMap<String, String>")]
pub struct PerCli(BTreeMap<String, String>);

/// A `null` of an older file is no choice.
impl From<BTreeMap<String, Option<String>>> for PerCli {
    fn from(read: BTreeMap<String, Option<String>>) -> Self {
        PerCli(read.into_iter().filter_map(|(k, v)| Some((k, v?))).collect())
    }
}

impl From<PerCli> for BTreeMap<String, String> {
    fn from(per: PerCli) -> Self {
        per.0
    }
}

impl PerCli {
    pub fn get(&self, provider: Provider) -> Option<&str> {
        self.0.get(provider.as_str()).map(String::as_str).filter(|m| !m.is_empty())
    }

    pub fn set(&mut self, provider: Provider, model: Option<String>) {
        match model.filter(|m| !m.is_empty()) {
            Some(model) => self.0.insert(provider.as_str().to_string(), model),
            None => self.0.remove(provider.as_str()),
        };
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The models of new chats, of the voice and of its tasks, and each role's effort.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleModels {
    /// New chats' model. Older files keep it as `claude_model` and
    /// `codex_model` beside [`KEY`] ([`Choice::parse`] reads them).
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub chats: PerCli,
    pub voice: PerCli,
    pub tasks: PerCli,
    /// The dispatchers' model: the system's and each project's (unless the
    /// project's dispatcher role names one). None: the voice's, as before.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub dispatcher: PerCli,
    pub efforts: Efforts,
    /// «Охрана» turned off: no agent's steps are checked. Off is the
    /// user's choice, so the default (and an older file) is on: the rules
    /// cost nothing but a look at each step, and only warn.
    #[serde(skip_serializing_if = "is_false")]
    pub guard_off: bool,
    /// «Продолжать после лимита» turned off: a chat the subscription's
    /// limit stopped waits for the user instead of going on by itself once
    /// the limit starts over (`nova-agentd`'s `resume`). On by default, as
    /// an older file reads.
    #[serde(skip_serializing_if = "is_false")]
    pub limit_resume_off: bool,
    /// «Задачи на других устройствах» turned off: Claude chats are not published in
    /// Claude's apps, and their CLIs sleep when idle as any other. On (the
    /// default, and an older file), every open published chat keeps its
    /// CLI running so the apps reach it at any time (`nova-agentd`'s
    /// `remote_keep`).
    #[serde(skip_serializing_if = "is_false")]
    pub remote_off: bool,
    /// The language Помощник speaks, by its code (`en`); none chosen:
    /// Russian, or `NOVA_LANG`'s ([`RoleModels::speak`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// «Во время ответа: в очередь»: a message sent while the agent works
    /// waits for its turn's end ([`crate::follow`]); off (the default, and
    /// an older file) it steers the running turn where the agent can.
    #[serde(skip_serializing_if = "is_false")]
    pub queue_follow: bool,
    /// Each CLI's models as the agent's page set them: hidden, the
    /// user's own, each one's effort ([`crate::model_prefs`]).
    #[serde(skip_serializing_if = "crate::model_prefs::ModelPrefs::is_empty")]
    pub models: crate::model_prefs::ModelPrefs,
    /// The model of a task's subagents, where its CLI takes one; a
    /// project's own subtasks role wins.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub subtasks: PerCli,
    /// The service model («Служебная модель»): it names chats and sums
    /// them up («Итог»); none: the CLI's own quick one.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub naming: PerCli,
    /// The text of «Итог» as the user changed it in Settings. Only a change
    /// is kept: none (the default, and an older file) runs the built-in
    /// text ([`crate::summary::DEFAULT_PROMPT`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_prompt: Option<String>,
    /// The agent each role runs on, and its fallback ([`crate::role_agents`]).
    #[serde(skip_serializing_if = "crate::role_agents::RoleAgents::is_empty")]
    pub agents: crate::role_agents::RoleAgents,
    /// The quick voice's model («Быстрый голос»): one short live phrase in
    /// a voice talk while the dispatcher thinks; none: its CLI's quick one.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub quick: PerCli,
    /// «Быстрый голос» turned off: the talk is silent until the dispatcher
    /// answers, as before. On by default, as an older file reads.
    #[serde(skip_serializing_if = "is_false")]
    pub quick_off: bool,
    /// «Предел контекста» and «Автосжатие» ([`crate::window::Prefs`]).
    #[serde(skip_serializing_if = "crate::window::Prefs::is_default")]
    pub context: crate::window::Prefs,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The CLI new chats run on and its chats' model, as Settings chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub provider: Provider,
    pub model: Option<String>,
}

impl Choice {
    /// From a `settings.json`'s text: `assistant` is the CLI's place in
    /// [`providers::all`] (an unknown one: the first); the model is
    /// [`RoleModels::chats`]', else an older file's `<id>_model`.
    pub fn parse(settings: &str) -> Choice {
        let v: Value = serde_json::from_str(settings).unwrap_or_default();
        let index = v.get("assistant").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut models = RoleModels::parse(settings);
        // «Роли» chose the agent of chats: its CLI.
        let provider = match &models.agents.chats {
            Some(chats) => chats.agent.provider,
            None => providers::all().get(index).map(|a| a.id()).unwrap_or_default(),
        };
        models.adopt_older(&v);
        Choice { provider, model: models.chats.get(provider).map(String::from) }
    }
}

impl RoleModels {
    /// Take chats' models a file older than [`RoleModels::chats`] kept
    /// beside [`KEY`] (`claude_model`, `<id>_model`), unless chosen anew.
    pub fn adopt_older(&mut self, settings: &Value) {
        for adapter in providers::all() {
            let older = settings.get(format!("{}_model", adapter.id())).and_then(Value::as_str);
            if let Some(model) = older.filter(|_| self.chats.get(adapter.id()).is_none()) {
                self.chats.set(adapter.id(), Some(model.to_string()));
            }
        }
    }
}

/// The effort of each role ([`crate::effort`]); `None`: the CLI's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Efforts {
    pub chats: PerCli,
    pub voice: PerCli,
    pub tasks: PerCli,
    /// A task's subagents' ([`RoleModels::subtasks`]).
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub subtasks: PerCli,
    /// The dispatchers' ([`RoleModels::dispatcher`]); none: the voice's.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub dispatcher: PerCli,
    /// The service model's ([`RoleModels::naming`]): chats' summaries.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub naming: PerCli,
    /// The quick voice's ([`RoleModels::quick`]); none: the lowest its model takes.
    #[serde(skip_serializing_if = "PerCli::is_empty")]
    pub quick: PerCli,
}

/// Whose effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Chats,
    Voice,
    Tasks,
}

impl Efforts {
    pub fn of(&self, role: Role) -> &PerCli {
        match role {
            Role::Chats => &self.chats,
            Role::Voice => &self.voice,
            Role::Tasks => &self.tasks,
        }
    }

    pub fn of_mut(&mut self, role: Role) -> &mut PerCli {
        match role {
            Role::Chats => &mut self.chats,
            Role::Voice => &mut self.voice,
            Role::Tasks => &mut self.tasks,
        }
    }
}

impl RoleModels {
    /// Settings' model before a session or project override, on the CLI actually used.
    pub fn session_model(&self, cli: Provider, role: crate::wire::Role, task: bool, secretary: bool) -> Option<&str> {
        use crate::wire::Role::*;
        match role {
            Companion => self.voice.get(cli).or_else(|| if secretary && cli == Provider::CLAUDE { Some("sonnet") } else { fast_model(cli) }),
            Dispatcher => self.dispatcher.get(cli).or_else(|| self.voice.get(cli)).or_else(|| fast_model(cli)),
            _ if task => self.tasks.get(cli),
            _ => self.chats.get(cli),
        }
    }

    /// Settings' effort for this session, falling back to its effective model's preference.
    pub fn session_effort(&self, cli: Provider, role: crate::wire::Role, task: bool, model: Option<&str>) -> Option<&str> {
        use crate::wire::Role::*;
        let e = &self.efforts;
        let level = match role {
            Companion => e.voice.get(cli),
            Dispatcher => e.dispatcher.get(cli).or_else(|| e.voice.get(cli)),
            _ if task => e.tasks.get(cli),
            _ => e.chats.get(cli),
        };
        level.or_else(|| self.models.effort(cli, model?))
    }

    /// The choice in a `settings.json`'s text; anything unreadable is none.
    pub fn parse(settings: &str) -> RoleModels {
        serde_json::from_str::<serde_json::Value>(settings).ok().and_then(|mut v| v.get_mut(KEY).map(serde_json::Value::take)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// The language chosen, if one is.
    pub fn lang(&self) -> Option<nova_words::lang::Lang> {
        self.lang.as_deref().and_then(nova_words::lang::Lang::from_code)
    }

    /// Speak the chosen language from now on; none chosen: as before.
    pub fn speak(&self) {
        if let Some(lang) = self.lang() {
            nova_words::lang::set(lang);
        }
    }

    /// The choice in the file at `path`.
    pub fn read(path: &Path) -> RoleModels {
        Self::parse(&std::fs::read_to_string(path).unwrap_or_default())
    }

    /// «Итог»'s text as the user wrote it, trimmed; blank is none, so the
    /// built-in text runs. Longer than [`crate::summary::MAX`] it is cut
    /// there: the service sends it with every summary, so it stays short.
    pub fn summary_prompt_text(&self) -> Option<String> {
        let text: String = self.summary_prompt.as_deref()?.trim().chars().take(crate::summary::MAX).collect();
        (!text.is_empty()).then_some(text)
    }
}

/// `$XDG_CONFIG_HOME/nova/settings.json` (default `~/.config/nova`), the
/// compositor's settings.
pub fn settings_path() -> PathBuf {
    nova_paths::xdg::settings()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_from_settings_beside_other_keys() {
        let m = RoleModels::parse(r#"{"assistant":0,"role_models":{"voice":{"claude":"sonnet"},"tasks":{"codex":"gpt-5","claude":""}}}"#);
        assert_eq!((m.voice.get(Provider::CLAUDE), m.voice.get(Provider::CODEX)), (Some("sonnet"), None));
        assert_eq!((m.tasks.get(Provider::CODEX), m.tasks.get(Provider::CLAUDE)), (Some("gpt-5"), None), "an empty one is none");
        assert_eq!(RoleModels::parse("not json"), RoleModels::default());
        assert_eq!(RoleModels::parse(r#"{"role_models":7}"#), RoleModels::default());
        assert_eq!(RoleModels::parse(r#"{"role_models":{"voice":{"claude":null,"codex":"o4"}}}"#).voice.get(Provider::CODEX), Some("o4"), "a null is no choice");
    }

    #[test]
    fn the_quick_voice_is_on_unless_turned_off_and_kept_short() {
        let older = RoleModels::parse(r#"{"role_models":{"voice":{"claude":"sonnet"}}}"#);
        assert!(!older.quick_off && older.quick.get(Provider::CLAUDE).is_none(), "an older file: on, its CLI's quick model");
        let mut m = RoleModels { quick_off: true, ..RoleModels::default() };
        m.quick.set(Provider::CLAUDE, Some("haiku".into()));
        m.efforts.quick.set(Provider::CLAUDE, Some("low".into()));
        let text = serde_json::to_string(&m).unwrap();
        assert!(text.contains(r#""quick":{"claude":"haiku"}"#) && text.contains(r#""quick_off":true"#), "{text}");
        assert_eq!(serde_json::from_str::<RoleModels>(&text).unwrap(), m);
        assert!(!serde_json::to_string(&RoleModels::default()).unwrap().contains("quick"), "nothing written while untouched");
    }

    #[test]
    fn the_summarys_own_text_is_kept_only_when_written() {
        let mut m = RoleModels::default();
        assert!(!serde_json::to_string(&m).unwrap().contains("summary_prompt"), "none: not written");
        assert_eq!(m.summary_prompt_text(), None);
        m.summary_prompt = Some(" \n ".into());
        assert_eq!(m.summary_prompt_text(), None, "blank is the built-in text");
        m.summary_prompt = Some(format!("  Коротко.{}", "я".repeat(crate::summary::MAX)));
        let text = m.summary_prompt_text().unwrap();
        assert!(text.starts_with("Коротко.") && text.chars().count() == crate::summary::MAX);
        let back = RoleModels::parse(&format!(r#"{{"role_models":{}}}"#, serde_json::to_string(&m).unwrap()));
        assert_eq!(back.summary_prompt, m.summary_prompt);
    }

    #[test]
    fn set_and_written_without_empty_keys() {
        let mut m = RoleModels::default();
        m.voice.set(Provider::CODEX, Some("gpt-6-luna".into()));
        m.tasks.set(Provider::CLAUDE, Some(String::new()));
        m.efforts.voice.set(Provider::CLAUDE, Some("low".into()));
        assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"voice":{"codex":"gpt-6-luna"},"tasks":{},"efforts":{"chats":{},"voice":{"claude":"low"},"tasks":{}}}"#);
        assert_eq!(RoleModels::parse(r#"{"role_models":{"voice":{"claude":"opus"}}}"#).efforts, Efforts::default(), "an older file has no efforts");
        assert!(!RoleModels::parse(r#"{"role_models":{}}"#).guard_off, "«Охрана» is on unless turned off");
        m.guard_off = true;
        assert!(serde_json::to_string(&m).unwrap().ends_with(r#""guard_off":true}"#));
        m.lang = Some("en".into());
        assert!(serde_json::to_string(&m).unwrap().ends_with(r#""guard_off":true,"lang":"en"}"#));
    }

    #[test]
    fn the_dispatchers_choice_is_its_own_and_an_older_file_has_none() {
        let m = RoleModels::parse(r#"{"role_models":{"voice":{"claude":"haiku"},"dispatcher":{"claude":"opus"},"efforts":{"dispatcher":{"claude":"high"}}}}"#);
        assert_eq!((m.dispatcher.get(Provider::CLAUDE), m.efforts.dispatcher.get(Provider::CLAUDE)), (Some("opus"), Some("high")));
        let older = RoleModels::parse(r#"{"role_models":{"voice":{"claude":"haiku"}}}"#);
        assert_eq!(older.dispatcher.get(Provider::CLAUDE), None, "none: the voice's, as before");
        assert!(!serde_json::to_string(&older).unwrap().contains("dispatcher"), "not written while none is chosen");
    }

    #[test]
    fn the_language_is_read_by_its_code() {
        use nova_words::lang::Lang;
        assert_eq!(RoleModels::parse(r#"{"role_models":{"lang":"uk"}}"#).lang(), Some(Lang::Uk));
        assert_eq!(RoleModels::parse(r#"{"role_models":{"lang":"de"}}"#).lang(), None, "not one Помощник speaks");
        assert_eq!(RoleModels::parse(r#"{"role_models":{}}"#).lang(), None);
    }

    #[test]
    fn the_chosen_cli_and_its_chats_model_older_files_too() {
        let older = Choice::parse(r#"{"assistant":1,"codex_model":"gpt-5","claude_model":"opus"}"#);
        assert_eq!(older, Choice { provider: Provider::CODEX, model: Some("gpt-5".into()) });
        let newer = Choice::parse(r#"{"assistant":0,"claude_model":"opus","role_models":{"chats":{"claude":"sonnet"}}}"#);
        assert_eq!(newer, Choice { provider: Provider::CLAUDE, model: Some("sonnet".into()) }, "the newer place wins");
        assert_eq!(Choice::parse(r#"{"assistant":99,"claude_model":""}"#), Choice { provider: Provider::CLAUDE, model: None });
        let mut m = RoleModels::default();
        m.chats.set(Provider::named("gemini"), Some("gemini-3-pro".into()));
        assert_eq!(serde_json::to_string(&m.chats).unwrap(), r#"{"gemini":"gemini-3-pro"}"#, "any CLI's id is a key");
        let roles = r#"{"assistant":0,"role_models":{"chats":{"codex":"gpt-5"},"agents":{"chats":{"agent":{"provider":"codex","account":3}}}}}"#;
        assert_eq!(Choice::parse(roles), Choice { provider: Provider::CODEX, model: Some("gpt-5".into()) }, "«Роли» chose the CLI");
    }
}
