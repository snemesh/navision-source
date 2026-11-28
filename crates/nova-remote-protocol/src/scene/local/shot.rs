// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot overlay, drawn by the client: the server says what it
//! shows (the picker, a countdown, a flash) and when the countdown and the
//! flash started, as moments it numbers; the client lays it out with the
//! shell's own code (`nova_shell_ui::build_shot`), runs the countdown and
//! the flash on its own clock and leads a selection dragged out under its
//! own pointer, telling the server the area as it is let go of
//! (`crate::Input::ShotArea`). The thumbnail and the loupe stay the server's.

use super::KeyHeld;
use nova_anim::RectF;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShotModel {
    /// The screen's size and the part of it the shell is laid out in
    /// (logical points of the screen).
    pub size: (f32, f32),
    pub zone: RectF,
    pub picker: Option<PickerModel>,
    pub countdown: Option<CountdownModel>,
    pub flash: Option<FlashModel>,
}

/// The picker as the screen shows it (`nova_shell_ui::PickerView`, without
/// what the client has of its own: the button under its pointer, the
/// selection's handles while it drags one out).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PickerModel {
    pub kind: ShotKind,
    pub mode: ShotMode,
    /// The selection, where it is on this screen.
    pub area: Option<RectF>,
    /// Physical pixels a point: the selection's size under it.
    pub scale: f64,
    /// Window mode: the window under the pointer.
    pub window: Option<ShotWindow>,
    /// The pointer is on this screen.
    pub here: bool,
    /// The panel or the share bar stands on this screen.
    pub toolbar: bool,
    pub cursor: bool,
    pub timer: u32,
    pub output_name: String,
    pub hint: Option<String>,
    pub text: bool,
    pub record: bool,
    pub sound: RecSound,
    /// The glass button Enter or Esc holds down.
    pub key: Option<KeyHeld<ShotButton>>,
    /// The last area taken on this screen, in its points: a sliver dragged
    /// out gives way to it.
    pub last_area: Option<RectF>,
}

/// The panel's glass buttons a key holds down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShotButton {
    /// Close (Esc).
    Close,
    /// «Снять» or «Показать» (Enter).
    Capture,
}

/// `nova_shell_ui::ShotKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShotKind {
    Quick,
    Panel,
    Share,
}

/// `nova_shell_ui::ShotMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShotMode {
    Screen,
    Window,
    Area,
}

/// `nova_shell_ui::RecSound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecSound {
    Off,
    Mic,
    System,
    Both,
}

/// `nova_shell_ui::WindowPick`: the window under the pointer, in the screen's points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShotWindow {
    pub rect: RectF,
    pub name: String,
    pub radius: f32,
}

/// A timed capture counting down on this screen. Its equality leaves out
/// `ago_ms`: the same countdown gathered a frame later is no news.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CountdownModel {
    /// The whole delay.
    pub total_ms: u64,
    /// When it started, as the server numbers its moments: another number
    /// is another countdown.
    pub started: u64,
    /// What it will take and the radius of its corners; none: the screen.
    pub target: Option<(RectF, f32)>,
    /// How long ago it started when sent: a client that comes in on it (a
    /// reconnect) goes on from there.
    #[serde(default)]
    pub ago_ms: u64,
}

impl PartialEq for CountdownModel {
    fn eq(&self, other: &Self) -> bool {
        (self.total_ms, self.started, self.target) == (other.total_ms, other.started, other.target)
    }
}

impl CountdownModel {
    /// The whole delay.
    pub fn total(&self) -> Duration {
        Duration::from_millis(self.total_ms)
    }

    /// How long ago it started when sent.
    pub fn ago(&self) -> Duration {
        Duration::from_millis(self.ago_ms)
    }
}

/// A capture's flash on this screen; its equality leaves out `ago_ms`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct FlashModel {
    /// What the capture took.
    pub rect: RectF,
    /// When it went off, as the server numbers its moments.
    pub started: u64,
    /// How long ago it went off when sent.
    #[serde(default)]
    pub ago_ms: u64,
}

impl FlashModel {
    /// How long ago it went off when sent.
    pub fn ago(&self) -> Duration {
        Duration::from_millis(self.ago_ms)
    }
}

impl PartialEq for FlashModel {
    fn eq(&self, other: &Self) -> bool {
        (self.rect, self.started) == (other.rect, other.started)
    }
}
