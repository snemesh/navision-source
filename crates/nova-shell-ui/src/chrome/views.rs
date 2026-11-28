// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the shell's panels are told: the power menu and agents, beside
//! [`ShellInput`]. Settings' sections have theirs in
//! their own modules (`settings/`).

use super::*;

/// What the power menu shows.
#[derive(Default)]
pub struct PowerView<'a> {
    /// The user's full name, and `login@host` under it.
    pub name: &'a str,
    pub account: &'a str,
    /// «Перезапустить NovaOS» needs `nova-session`, which starts the shell again.
    pub can_restart: bool,
    /// The action waiting for confirmation.
    pub confirm: Option<PowerAction>,
    /// Why the last action failed; empty when nothing did.
    pub error: &'a str,
    /// A restart waits for the agents, this many of them at work: the
    /// menu offers to call it off instead of arming it.
    pub pending: Option<usize>,
    /// The pending restart is an installed update's: it waits also for
    /// the user to be away and for a voice conversation to end.
    pub pending_update: bool,
    /// Agents of nova-agentd at work now.
    pub working: usize,
    /// Claude Desktop's local sessions, which a restart stops.
    pub local_claude: usize,
    /// The programs a restart closes and starts again, by name.
    pub reopen: &'a [String],
    /// There is no console to quit to — the one who connects next starts
    /// the desk again — so «Выйти в терминал» is «Перезапустить стол».
    pub quit_restarts: bool,
}

/// What the top bar's agent indicator shows: the sessions of `nova-agentd`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AgentsView {
    /// Sessions at work or waiting for the user while `busy`, else all of them.
    pub count: usize,
    /// An agent works or waits for an answer: the indicator turns into a
    /// chip and a ring runs around its icon.
    pub busy: bool,
    /// Where the ring's arc is, in degrees.
    pub spin: u16,
    /// The service itself: the left pill's icon and its popover.
    pub service: AgentsService,
    /// Open sessions, agents at work and agents waiting for an answer.
    pub sessions: usize,
    pub working: usize,
    pub waiting: usize,
    /// Tasks the user's own desktop is lent to now by a dispatcher
    /// (`nova_agent::user_desk`): a mark on the indicator says so while it lasts.
    pub lent: usize,
}

/// A running app as its .desktop file presents it.
#[derive(Debug, Clone, PartialEq)]
pub struct AppLook {
    pub app_id: String,
    pub name: String,
    /// The icon, decoded; `None` when the app has none NovaOS can read.
    pub icon: Option<Bitmap>,
}
