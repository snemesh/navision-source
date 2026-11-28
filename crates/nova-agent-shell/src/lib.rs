// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's side of the System Brain service, free of Wayland: what the
//! compositor keeps about `nova-agentd` while the service does the work.
//! Whether it answers and how a restart from the shell goes is
//! [`service`], running that restart off the main thread is [`restart`];
//! which news of the Помощник's sessions becomes a banner is [`notices`];
//! a restart of NovaOS that waits for the agents is [`pending`].
//! `nova-comp/src/agent/service/` and `pending_restart/` put it on `NovaState`.

pub mod notices;
pub mod pending;
pub mod restart;
pub mod service;
