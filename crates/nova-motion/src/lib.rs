// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Human-like input schedules: how a person would move the mouse and type.
//!
//! An agent that tests an app drives the real pointer and keyboard, and it must
//! move like a human so the test reflects human use. Every planner here turns
//! a gesture into a list of [`Step`]s — an offset from the start and an input
//! action — that the compositor replays on a timer. Nothing here knows about
//! Wayland, the wall clock or threads, and all randomness comes from a `seed`,
//! so a run that found a bug can be repeated move for move.

mod gesture;
mod keyboard;
mod layout;
mod mouse;
mod path;
mod profile;
mod rng;
mod swipe;
mod timeline;

use std::ops::{Add, Mul, Sub};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use gesture::{plan, Gesture};
pub use keyboard::{press_keys, type_text};
pub use mouse::{click, drag, scroll};
pub use path::move_to;
pub use profile::{Pace, Profile};
pub use rng::Rng;
pub use swipe::swipe;
pub use timeline::TOO_LONG;
pub(crate) use timeline::Timeline;

/// A position in logical desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn dist(self, other: Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}

impl Mul<f64> for Point {
    type Output = Point;
    fn mul(self, k: f64) -> Point {
        Point::new(self.x * k, self.y * k)
    }
}

/// Size of the thing being aimed at, in logical pixels; zero means an exact point.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

impl Size {
    pub const POINT: Size = Size { w: 0.0, h: 0.0 };

    pub const fn new(w: f64, h: f64) -> Self {
        Self { w, h }
    }

    /// Width used by Fitts' law: the narrower side, at least one pixel.
    pub(crate) fn fitts_width(self) -> f64 {
        self.w.min(self.h).max(1.0)
    }
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

/// One input event the compositor injects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Put the pointer at this absolute position.
    Move(Point),
    Press(Button),
    Release(Button),
    /// Scroll by `dx`/`dy` pixels; `discrete` carries wheel notches for a wheel.
    Scroll {
        dx: f64,
        dy: f64,
        discrete: Option<(i32, i32)>,
    },
    /// A key that produces this character (down = true, up = false).
    Char(char, bool),
    /// A named key: `enter`, `backspace`, `ctrl`, `shift`, `left`, `f5`, `t`, …
    Key(String, bool),
    /// Fingers touch the touchpad and start a swipe.
    SwipeBegin { fingers: u32 },
    /// The fingers moved by `dx`/`dy` touchpad units.
    SwipeUpdate { dx: f64, dy: f64 },
    /// The fingers lift (`cancelled`: libinput gave the swipe up).
    SwipeEnd { cancelled: bool },
}

/// An action and when to do it, counted from the start of the gesture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub at: Duration,
    pub action: Action,
}
