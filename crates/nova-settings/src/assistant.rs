// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Помощник: the subscription, the user's own model servers
//! and how each is doing, each role's model and effort, autonomy, full
//! access, «Охрана» and going on after the subscription's limit.

use serde::{Deserialize, Serialize};

/// What Помощник shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AssistantModel {
    /// System Brain's subscription: index into `assistants`.
    pub assistant: usize,
    /// Per subscription: name, status line, and whether it is ready to use.
    pub assistants: Vec<(String, String, bool)>,
    /// New chats, the voice and the tasks it starts: each one's model and
    /// effort on the chosen subscription.
    pub roles: Vec<RoleModel>,
    /// The menu open over a role's row.
    pub role_menu: Option<(usize, RolePick)>,
    /// 0 ask, 1 act alone except what is risky.
    pub autonomy: usize,
    /// A message sent while the agent works: 0 corrects it at once
    /// (steers), 1 waits in the queue. 0 from an older compositor.
    #[serde(default)]
    pub follow: usize,
    /// The language Помощник speaks: index into `nova_words::lang::ALL`
    /// (0 Russian, what an older compositor means by saying none).
    #[serde(default)]
    pub lang: usize,
    /// Agents uncaged, sudo without a password.
    pub full_access: FullAccess,
    /// Banners when a session finishes, fails or asks
    /// ([`crate::SettingKey::AgentNotices`]); off from an older compositor.
    #[serde(default)]
    pub notices: bool,
    /// «Охрана» watches the agents' steps and warns (`nova-agentd`'s guard).
    /// An older compositor does not say it: read as on, its default.
    #[serde(default = "on")]
    pub guard: bool,
    /// «Продолжать после лимита»: a chat the subscription's limit stopped
    /// goes on by itself once it resets (`nova-agentd`'s resume). An older
    /// compositor does not say it: read as on, its default.
    #[serde(default = "on")]
    pub limit_resume: bool,
    /// The user's own model servers (LLM profiles); empty from an older
    /// compositor, or before they are read.
    #[serde(default)]
    pub servers: Vec<ServerRow>,
    #[serde(default)]
    pub testing: crate::testing::TestingModel,
}

/// A model server's row: its name, address and model, and how it is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ServerRow {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub name: String,
    /// «192.0.2.29:8080 · deepseek-v4.1-flash».
    pub sub: String,
    /// `Some(true)` works, `Some(false)` does not, `None` not known yet.
    pub ok: Option<bool>,
    /// «Работает», «Ключ не принят», «Проверяю…».
    pub word: String,
    /// The CLI that runs it, by its id («claude»); empty from an older compositor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cli: String,
    /// The window its model holds, as the server said it
    /// (`nova_agent::window::server`); `None`: it said none, or not asked yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    /// The window set on its profile's form (`Profile::window`); `None`: none set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<u64>,
}

fn on() -> bool {
    true
}

/// A role's choices: names of the models and of the efforts it may take
/// (the first of each: what it runs when nothing is chosen) and the chosen ones.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RoleModel {
    pub models: Vec<String>,
    pub model: usize,
    pub efforts: Vec<String>,
    pub effort: usize,
}

/// «Полный доступ»: on or off, and whether the password dialog for the
/// change is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FullAccess {
    pub on: bool,
    /// Turning it on or off waits for the password (or for the command).
    pub pending: bool,
}

/// What a role's menu chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RolePick {
    Model,
    Effort,
    /// The agent the role runs on (Роли).
    Agent,
    /// The agent it falls back to (Роли).
    Fallback,
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssistantAction {
    /// The subscription, by index into [`AssistantModel::assistants`].
    Subscription(usize),
    /// Open (or close, when it is open) the menu of role `0` (index into
    /// [`AssistantModel::roles`]): its model or its effort.
    RoleMenu(usize, RolePick),
    /// Choose item `2` of role `0`'s model or effort.
    PickRole(usize, RolePick, usize),
    CloseRoleMenu,
    Autonomy(usize),
    /// «Во время ответа»: 0 steer, 1 queue ([`AssistantModel::follow`]).
    Follow(usize),
    /// The language Помощник speaks, by index into `nova_words::lang::ALL`.
    Lang(usize),
    /// Full access for agents on or off: asks for the password through `nova-sudo`.
    FullAccess(bool),
    /// «Охрана» on or off.
    Guard(bool),
    /// «Продолжать после лимита» on or off.
    LimitResume(bool),
    /// «Задачи на других устройствах» on or off: open Claude chats kept reachable from
    /// Claude Desktop, claude.ai/code and the phone.
    ClaudeRemote(bool),
    /// «Агенты»: the Помощник window's page of the user's own model servers.
    Agents,
    /// Server `0` (index into [`AssistantModel::servers`]): its form in
    /// the Помощник window.
    Server(usize),
    /// «Добавить сервер…»: a new server's form there.
    AddServer,
    /// «Освободить место»: the Помощник window's page of what its chats and
    /// tasks left on the disk.
    Reclaim,
    TestingWorkspace(usize),
    TestingAccount(usize),
    /// «Итог чата» → «Сбросить»: the user's text goes, the built-in one runs.
    SummaryReset,
    /// «Итог чата» → «Взять встроенный»: the built-in text into the field,
    /// to change from there.
    SummaryBuiltIn,
}
