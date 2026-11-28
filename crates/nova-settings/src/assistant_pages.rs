// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's settings beside «Агенты» and «Роли», each a section of
//! its own window: «Поведение» (how much it does alone, a message sent
//! while it works, its language, banners), «Безопасность» (full access,
//! «Охрана»), «Лимиты» (each subscription's limits) and «Итог чата» (the
//! text a chat's summary is asked with). Their controls are
//! Помощник's ([`crate::AssistantAction`]), as on its page in Settings.

use crate::{Field, FullAccess};
use serde::{Deserialize, Serialize};

/// What Поведение shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorModel {
    /// 0 ask, 1 act alone except what is risky.
    pub autonomy: usize,
    /// A message sent while the agent works: 0 steers, 1 waits in the queue.
    pub follow: usize,
    /// The language Помощник speaks: index into `nova_words::lang::ALL`.
    pub lang: usize,
    /// Banners when a session finishes, fails or asks.
    pub notices: bool,
    /// «Задачи на других устройствах»: open Claude chats stay reachable from Claude's
    /// apps (`nova-agentd`'s `remote_keep`). Off from an older compositor,
    /// which does not say it.
    pub claude_remote: bool,
    #[serde(default)]
    pub testing: crate::testing::TestingModel,
}

/// What Безопасность shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityModel {
    pub full_access: FullAccess,
    /// «Охрана» watches the agents' steps and warns.
    pub guard: bool,
}

/// What Лимиты shows: a row per subscription that has heard its limits.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitsModel {
    pub rows: Vec<LimitRow>,
    /// «Продолжать после лимита»: a chat the limit stopped goes on by
    /// itself once it resets.
    pub resume: bool,
}

/// A subscription and its limits: each window's name and how much of it
/// is used, in percent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitRow {
    /// «Claude · Рабочая».
    pub title: String,
    /// Who is signed in, the plan.
    pub line: String,
    pub limits: Vec<(String, u8)>,
}

/// What «Итог чата» shows: the user's own text of «Итог» in its field
/// (empty: the built-in one runs) and whether there is one to reset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SummaryModel {
    pub prompt: Field,
    /// A text of the user's is kept: «Сбросить» has something to do.
    pub own: bool,
}
