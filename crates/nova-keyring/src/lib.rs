// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS and the keyring (gnome-keyring, the Secret Service of the
//! session): asking for its password in NovaOS's own window, and telling a
//! locked keyring from a missing key. docs/adr/0002-keyring-login.md has the
//! whole picture: the login password unlocks the keyring (PAM), and when
//! it is locked all the same NovaOS asks.
//!
//! - [`adopt`]: one keyring for everything, the one the login password opens;
//! - [`exchange`]: gcr's secret exchange, how the password crosses the bus;
//! - [`prompter`]: the system prompter gnome-keyring calls
//!   (`org.gnome.keyring.SystemPrompter`), its core and its D-Bus adapter;
//! - [`secrets`]: a Secret Service client that says whether a key is
//!   there, locked away, or the keyring did not answer.

pub mod adopt;
pub mod exchange;
pub mod prompter;
pub mod secrets;
