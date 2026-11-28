// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мышь и трекпад: how the pointer and scrolling feel.

use serde::{Deserialize, Serialize};

/// What Мышь и трекпад shows: its switches and its two speeds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseModel {
    /// Inverted ("natural") scrolling, as on macOS.
    pub natural_scroll: bool,
    /// «Скорость указателя», 0 to 1 along libinput's range (½ its default).
    pub pointer_speed: f32,
    /// «Скорость прокрутки», 0 to 1 (½ scrolls as the device does).
    pub scroll_speed: f32,
    /// The pointer goes further the faster the hand moves (libinput's
    /// adaptive profile); off: the same distance whatever the pace (flat).
    pub acceleration: bool,
    /// A tap on the trackpad clicks.
    pub tap_to_click: bool,
    /// A click with two fingers is the right click, with three the middle
    /// one (libinput's clickfinger); off: by where on the pad it clicks.
    pub two_finger_click: bool,
    /// The trackpad rests while the keyboard types.
    pub typing_rests_trackpad: bool,
}

impl Default for MouseModel {
    fn default() -> Self {
        MouseModel { natural_scroll: false, pointer_speed: 0.5, scroll_speed: 0.5, acceleration: true, tap_to_click: false, two_finger_click: true, typing_rests_trackpad: true }
    }
}
