// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's password windows: the dialog of `nova-polkit-agent` (an
//! administrator's password for polkit and the root broker) and of
//! `nova-keyring-prompter` (the keyring's password for gnome-keyring).
//! Both are the same [`window`], driven through its mailbox.

pub mod window;

#[cfg(test)]
mod prints;
