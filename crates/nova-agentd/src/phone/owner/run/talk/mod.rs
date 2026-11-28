// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's voice at the owner (plan R8): one admitted `Intent::Talk` connection is one lease of the session's
//! talk — the state machine without I/O ([`lease`]) and the loop that runs it over the TLS channel, `nova-voxd`
//! (sound from and to the client, protocol 11) and the Hub's own talk requests ([`serve`]).
pub(super) mod direct;
pub(super) mod lease;
pub(super) mod serve;
mod stream;
mod waiting;
