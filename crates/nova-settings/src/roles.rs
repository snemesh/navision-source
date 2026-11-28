// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Роли: who does which work — new chats, the voice
//! (the dispatcher), the tasks it starts, their subagents and the names
//! of chats — each a row of its agent, model, effort and fallback
//! (`nova_agent::role_agents`, `nova_agent::roles`).

use crate::RolePick;
use serde::{Deserialize, Serialize};

/// What Роли shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RolesModel {
    pub rows: Vec<RoleRow>,
    /// The menu open over a row: which of its choices.
    pub menu: Option<(usize, RolePick)>,
}

/// A role: what it is and its four choices.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleRow {
    pub title: String,
    pub sub: String,
    pub agent: Choice,
    pub model: Choice,
    pub effort: Choice,
    pub fallback: Choice,
}

/// One choice of a role: its items and the chosen one; `fixed`: shown,
/// not chosen here (the subagents run on their task's agent).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub items: Vec<String>,
    pub chosen: usize,
    pub fixed: bool,
}

impl Choice {
    /// Shown only: `label`.
    pub fn fixed(label: &str) -> Choice {
        Choice { items: vec![label.into()], chosen: 0, fixed: true }
    }

    pub fn label(&self) -> &str {
        self.items.get(self.chosen).or(self.items.first()).map_or("", String::as_str)
    }

    /// The choice `pick` of `row`.
    pub fn of(row: &RoleRow, pick: RolePick) -> &Choice {
        match pick {
            RolePick::Agent => &row.agent,
            RolePick::Model => &row.model,
            RolePick::Effort => &row.effort,
            RolePick::Fallback => &row.fallback,
        }
    }
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolesAction {
    /// Open (or close, when it is open) row `0`'s menu of `1`.
    Menu(usize, RolePick),
    /// Item `2` of row `0`'s `1`.
    Pick(usize, RolePick, usize),
    CloseMenu,
}
