// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agents' side of the compositor: what System Brain and the sandboxed
//! agents reach and what shows them — «Стол агента» ([`desk`]), the agent
//! folder and its sockets ([`folder`]), the agent's hands on the real
//! pointer and keyboard ([`hands`]), the programs it starts ([`spawn`]),
//! the service in the top bar ([`service`]), what Settings knows of the
//! agent CLIs ([`assistant`]) and of the user's own model servers
//! ([`servers`]), «Полный доступ» ([`full_access`]) and the
//! restart that waits for agents ([`pending_restart`]), and the user's
//! own yes or no to what an agent asks ([`ask`]).
//!
//! A namespace, not a subsystem: each module keeps its own type and fields
//! (`state.rs`, `CLOSED`), siblings here see only each other's methods.

pub(crate) mod agent_rows;
pub(crate) mod ask;
pub(crate) mod assistant;
pub(crate) mod desk;
pub(crate) mod folder;
pub(crate) mod full_access;
pub(crate) mod hands;
pub(crate) mod logins;
pub(crate) mod pending_restart;
pub(crate) mod servers;
pub(crate) mod windows;
pub(crate) mod service;
pub(crate) mod spawn;
pub(crate) mod subscriptions;
pub(crate) mod telegram;
