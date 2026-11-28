// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Phone access as the person at this computer sets it up, shared by Settings → Телефон and `nova-agentd`: whether it
//! is on and where it listens ([`access`], `~/.config/nova/phone.json`), and the client of the root authority
//! `nova-phone-authd` on the system bus ([`authority`], docs/phone/b2-authd-adapters.md). No pairing logic here: the
//! authority makes offers, keeps the registry and revokes; this only calls it.
pub mod access;
pub mod authority;
