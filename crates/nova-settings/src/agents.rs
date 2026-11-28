// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Агенты: everything the agents may run on — each
//! CLI's login of the user and the subscriptions of their own
//! (`nova_agent::accounts`), the user's model servers (LLM profiles) and
//! the ACP agents of `agents.json` — with how each is doing; an agent's
//! own page (its models: hidden, the user's own, each one's effort); and
//! adding one.

use crate::{Field, Tone};
use serde::{Deserialize, Serialize};

/// What Агенты shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentsModel {
    /// In groups: the subscriptions, the servers, the ACP agents.
    pub rows: Vec<AgentRow>,
    /// The CLIs a subscription of their own can be added to, by name
    /// («Claude», «Codex»): [`AgentsAction::AddSubscription`] by index here.
    pub addable: Vec<String>,
    /// Row `n` waits for «Убрать» to be pressed again.
    pub confirm: Option<usize>,
    /// What went wrong with the last change, in words for the person.
    pub error: Option<String>,
    /// An agent's page in place of the list.
    pub page: Option<AgentPage>,
    /// «Добавить агента» over the list.
    pub adding: Option<Adding>,
}

/// Which group a row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AgentKind {
    /// A CLI's login: the user's own or a subscription of their own.
    #[default]
    Subscription,
    /// The user's own model server, run through a CLI.
    Server,
    /// An agent of the Agent Client Protocol.
    Acp,
}

/// One agent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentRow {
    pub kind: AgentKind,
    /// «Claude», «Claude · Рабочая», «Local agent», «Gemini CLI».
    pub title: String,
    /// Who is signed in, its address and model, its command.
    pub line: String,
    /// How it is doing: «Нужен вход», «Работает», «Не отвечает».
    pub status: String,
    pub tone: Tone,
    /// The roles it runs: «Чаты · Голос · Задачи»; empty: none.
    pub roles: String,
    /// New chats of its CLI start on it.
    pub main: bool,
    /// A subscription of its own: it can be removed here.
    pub own: bool,
    /// It waits for a sign-in: «Войти».
    pub sign_in: bool,
    /// The subscription's limits as last heard: window and percent used.
    pub limits: Vec<(String, u8)>,
}

/// An agent's own page.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentPage {
    /// Its row in [`AgentsModel::rows`].
    pub row: usize,
    /// What it is: «CLI — Claude Code · claude», «Папка входа — …».
    pub facts: Vec<(String, String)>,
    /// The field of the login's name (a subscription's page only).
    pub name: Option<Field>,
    /// Its models, when its CLI has a list of them.
    pub models: Vec<ModelRow>,
    /// The efforts its models take, «По умолчанию» first.
    pub efforts: Vec<String>,
    /// The effort menu open over model `n`.
    pub effort_menu: Option<usize>,
    /// Models its CLI takes beyond its list and the page has not yet: id
    /// and name ([`AgentsAction::AddModel`] by index here).
    pub addable: Vec<(String, String)>,
    /// Their menu is open.
    pub add_menu: bool,
    /// Its models can be set here (a CLI with a list of them).
    pub has_models: bool,
    /// Its CLI's version as the CLI says it («codex-cli 0.169.1»): the
    /// «Версия» row, under «CLI».
    pub version: Option<String>,
    /// Its CLI has an updater of its own: «Обновить» on the «Версия» row
    /// ([`AgentsAction::Update`]).
    pub update: bool,
}

/// One model on an agent's page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelRow {
    pub id: String,
    pub label: String,
    /// Its effort when nothing else chooses one: index into
    /// [`AgentPage::efforts`] (0: the CLI's own).
    pub effort: usize,
    /// In the menus.
    pub shown: bool,
    /// The user's own: it can be removed.
    pub own: bool,
}

/// «Добавить агента»: the kinds, and the ACP command's form once chosen.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Adding {
    /// The form of an ACP agent of the user's own command is open.
    pub acp: bool,
    pub name: Field,
    pub command: Field,
}

/// What its controls do; `usize` is a row of [`AgentsModel::rows`] or a
/// model of the open page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentsAction {
    /// The agent's page.
    Open(usize),
    /// Back to the list.
    Back,
    /// Sign in there, in a terminal.
    SignIn(usize),
    /// Run its CLI's own updater, in a terminal; the page reads the
    /// version and the models again once the terminal closes.
    Update(usize),
    /// New chats of its CLI start on it.
    MakeMain(usize),
    /// «Убрать»: asks to be pressed again ([`AgentsModel::confirm`]).
    Remove(usize),
    /// Pressed again: it goes, its login with it.
    ConfirmRemove(usize),
    CancelRemove,
    /// A server's form in the Помощник window (address, key, model).
    EditServer(usize),
    /// «Добавить агента» opens, or closes.
    Add,
    CloseAdd,
    /// A new subscription of CLI `n` of [`AgentsModel::addable`]; its
    /// sign-in opens in a terminal.
    AddSubscription(usize),
    /// A model server: its form in the Помощник window.
    AddServer,
    /// The form of an ACP agent of the user's own command.
    AddAcp,
    /// Save that form.
    SaveAcp,
    /// The effort menu of model `n` opens, or closes.
    EffortMenu(usize),
    /// Model `0`'s effort is `1` of [`AgentPage::efforts`].
    Effort(usize, usize),
    /// Model `n` shown in the menus, or not.
    Show(usize, bool),
    /// «Добавить модель»'s menu opens, or closes.
    AddMenu,
    /// Add model `n` of [`AgentPage::addable`].
    AddModel(usize),
    /// Forget model `n`, one of the user's own.
    RemoveModel(usize),
    /// Save the name typed for subscription row `n`.
    Rename(usize),
}
