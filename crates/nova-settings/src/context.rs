// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Контекст: how much of a context a chat may fill
//! («Предел контекста»), whether chats and tasks are compacted ahead of it
//! («Автосжатие»), the window each role works in now, and the window of
//! each of the user's own model servers (`nova_agent::window`).

use serde::{Deserialize, Serialize};

/// What Контекст shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextModel {
    /// The limit's items: «Как у модели», then the presets, each saying
    /// when the chats' model holds less («800 тыс. · модель держит 200 тыс.»).
    pub limits: Vec<String>,
    pub limit: usize,
    /// Under the limit: what it does now («Чаты на Opus 5.5 — 600 тыс. из 1 млн»).
    pub limit_note: String,
    /// «Автосжатие» of chats and tasks.
    pub auto: bool,
    /// A row per role: its name and the window it works in now.
    pub roles: Vec<RoleWindow>,
    pub servers: Vec<ServerWindow>,
    pub menu: Option<ContextMenu>,
}

/// A role and its window: «Чаты · Opus 5.5», «600 тыс. из 1 млн».
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleWindow {
    pub title: String,
    pub line: String,
}

/// A model server and its window: what it said («131 тыс. · сказал
/// сервер», «окно неизвестно») and the window set by hand.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerWindow {
    pub name: String,
    pub line: String,
    /// «Как скажет сервер», then the windows to set.
    pub items: Vec<String>,
    pub chosen: usize,
}

/// Which menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextMenu {
    Limit,
    Server(usize),
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextAction {
    /// Open (or close, when it is open) a menu.
    Menu(ContextMenu),
    /// Item `0` of [`ContextModel::limits`].
    Limit(usize),
    Auto(bool),
    /// Item `1` of server `0`'s windows.
    Server(usize, usize),
    CloseMenu,
}
