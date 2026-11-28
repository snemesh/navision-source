// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wi‑Fi password window, drawn by the client: the server says whose
//! password it asks for, whether the last one was wrong and how many
//! characters are typed (never the text: the keys go to the server, which
//! types them), and which of its buttons a key holds down; the client lays
//! it out with the shell's own code (`nova_shell_ui::build_password`) and
//! presses its glass buttons under its own pointer.

use super::KeyHeld;
use nova_anim::RectF;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PasswordModel {
    /// The screen's size and the part of it the shell is laid out in
    /// (logical points of the screen).
    pub size: (f32, f32),
    pub zone: RectF,
    pub asks: Asks,
    /// The last one was not taken.
    pub wrong: bool,
    /// How many characters of the password are typed (the dots).
    pub typed: u32,
    /// The button Enter or Esc holds down.
    pub key: Option<KeyHeld<PasswordButton>>,
}

/// Whose password the window asks for (`nova_shell_ui::PasswordFor`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Asks {
    Network { ssid: String },
    /// A hidden network: its name as typed so far, and whether the keys go there.
    Hidden { name: String, on_name: bool },
}

/// The window's glass buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PasswordButton {
    /// «Подключиться · Enter».
    Submit,
    /// «Отмена · Esc».
    Cancel,
}
