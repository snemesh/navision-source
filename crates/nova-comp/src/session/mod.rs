// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own life as a session: coming up ([`startup`]), the power menu
//! and how it ends ([`power`]), what changes without a restart
//! ([`reload`]), the socket the session's holder keeps ([`held_socket`]),
//! what a panic leaves ([`crash`]), the dev build's mark ([`dev_build`]),
//! what comes back after a restart — windows' places ([`layout_snapshot`]),
//! programs ([`reopen`]), Claude's and the terminals' desktops
//! ([`claude_desks`], [`term_desks`]) — the polkit agent it starts
//! ([`polkit_agent`]), the user's standard folders ([`user_dirs`]) and
//! Игровой режим, a login session of its own ([`game`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields.

pub(crate) mod claude_desks;
pub(crate) mod crash;
pub(crate) mod dev_build;
pub(crate) mod game;
pub(crate) mod held_socket;
pub(crate) mod layout_snapshot;
pub(crate) mod polkit_agent;
pub(crate) mod power;
pub(crate) mod reload;
pub(crate) mod reopen;
pub(crate) mod startup;
pub(crate) mod term_desks;
pub(crate) mod user_dirs;
