// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lock screen, drawn by the client: the server says what it shows
//! (whose password the field takes, how many characters are typed — never
//! the text —, the time, the buttons, the layout, Caps Lock, whether the
//! user is at it) and when the caret's blink and the last shake started,
//! as moments it numbers; the client lays it out with the shell's own code
//! (`nova_shell_ui::build_lock`) and runs the caret and the shake on its
//! own clock with the shell's own look (`nova_shell_ui::LockLook`).

use nova_anim::RectF;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LockModel {
    /// The screen's size and the part of it the shell is laid out in
    /// (logical points of the screen).
    pub size: (f32, f32),
    pub zone: RectF,
    pub users: Vec<LockUser>,
    /// Whose password the field takes.
    pub selected: u32,
    /// How many characters of the password are typed (the dots).
    pub typed: u32,
    /// The password is being checked: the field waits, no caret.
    pub checking: bool,
    /// The line under the field.
    pub message: Option<String>,
    pub clock: String,
    pub date: String,
    pub buttons: Vec<LockButton>,
    /// The keyboard layout the password is typed in («EN», «RU»).
    pub layout: String,
    pub caps: bool,
    /// The user is at the screen: the picture, the field and the buttons show.
    pub awake: bool,
    /// When the caret's blink started (the last key, the lock).
    pub woke: Option<LockMoment>,
    /// When the last wrong password shook the field.
    pub shaken: Option<LockMoment>,
}

/// A user on the screen (`nova_shell_ui::LockUser`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LockUser {
    pub name: String,
    /// The letter of the round picture.
    pub initial: String,
}

/// `nova_shell_ui::LockButton`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockButton {
    Sleep,
    Reboot,
    PowerOff,
    SwitchUser,
}

/// A moment of the screen: when it happened, as the server numbers its
/// moments (another number is another blink or shake), and how long ago
/// when sent. Its equality leaves out `ago_ms`: the same blink gathered a
/// frame later is no news.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LockMoment {
    pub started: u64,
    /// How long ago it happened when sent: a client that comes in on it (a
    /// reconnect) goes on from there.
    #[serde(default)]
    pub ago_ms: u64,
}

impl PartialEq for LockMoment {
    fn eq(&self, other: &Self) -> bool {
        self.started == other.started
    }
}

impl LockMoment {
    /// How long ago it happened when sent.
    pub fn ago(&self) -> Duration {
        Duration::from_millis(self.ago_ms)
    }
}
