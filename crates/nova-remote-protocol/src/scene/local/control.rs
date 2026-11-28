// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre, drawn by the client: what it shows comes from the
//! server ([`ControlModel`]: the system as `nova-sysd` reports it, Фокус,
//! the night mode, where the keyboard is, the sheet open), how it moves is
//! the client's — it grows out of the top bar's right pill and back on the
//! client's clock (`nova_shell_ui::ControlLive`), a slider dragged follows
//! the client's pointer until the server's value comes back. The client
//! lays it out with the shell's own code, so it looks as the server's
//! would, to the pixel. Closed, the server sends [`ControlModel::closed`]
//! once and nothing of what it showed. The shell's types it names are
//! mirrored here, so the wire is this crate's and not the shell's insides.

use nova_anim::RectF;
use serde::{Deserialize, Serialize};

pub use nova_system::{FocusMode, Part, SystemState};

/// What the control centre shows: the shell's `ControlView`, owned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlModel {
    /// It is open (or opening). Closed, the rest is left as it was: the
    /// client takes it back into the pill from what it last showed.
    pub open: bool,
    /// The part of the screen it is laid out in, and the screen's size
    /// (logical points; a click anywhere outside closes it).
    pub zone: RectF,
    pub screen: (f32, f32),
    /// Where its panel stands, open and at rest.
    pub panel: RectF,
    /// The top bar's right pill as the server last drew it: where it grows
    /// from and goes back to.
    pub pill: RectF,
    /// Settings' «Движение» on the server: off, it dissolves in place.
    pub motion: bool,
    pub system: SystemState,
    pub focus: Option<FocusMode>,
    pub night: bool,
    /// Помощник: 0 asks before acting, 1 acts alone.
    pub autonomy: u8,
    /// Monitors connected (the second-screen button works with two).
    pub screens: u8,
    pub game: Game,
    /// Where the keyboard is; none until an arrow is pressed.
    pub ring: Option<Ring>,
    /// The slider the server's pointer holds: it shows its value in a tip.
    pub sliding: Option<Slider>,
    /// The sheet open over the tiles.
    pub sheet: Option<Sheet>,
}

impl Default for ControlModel {
    fn default() -> Self {
        let none = RectF::new(0.0, 0.0, 0.0, 0.0);
        ControlModel {
            open: false,
            zone: none,
            panel: none,
            screen: (0.0, 0.0),
            pill: none,
            motion: true,
            system: SystemState::default(),
            focus: None,
            night: false,
            autonomy: 0,
            screens: 1,
            game: Game::default(),
            ring: None,
            sliding: None,
            sheet: None,
        }
    }
}

impl ControlModel {
    /// The model of a closed control centre: nothing of what it showed.
    pub fn closed() -> Self {
        ControlModel::default()
    }
}

/// Игровой режим, as the round button shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub installed: bool,
    pub on: bool,
    pub shown: bool,
}

/// A tile of the control centre (`nova_shell_ui::ControlTile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tile {
    Network,
    Focus,
    Sliders,
    Buttons,
    Assistant,
}

/// Where the keyboard is (`nova_shell_ui::ControlRing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ring {
    Tile(Tile),
    Inner(Tile, u32),
}

/// A slider of the control centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slider {
    Volume,
    Brightness,
}

/// What a sheet is of (`nova_shell_ui::ControlSheet`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SheetKind {
    Wifi,
    Bluetooth,
    Sound,
    Focus,
    Battery,
}

/// The sheet open over the tiles, and where the keyboard is on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sheet {
    pub kind: SheetKind,
    pub ring: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn the_model_crosses_the_wire_whole() {
        let mut model = ControlModel { focus: Some(FocusMode::Work), ring: Some(Ring::Inner(Tile::Sliders, 1)), ..ControlModel::default() };
        model.sheet = Some(Sheet { kind: SheetKind::Wifi, ring: Some(2) });
        model.sliding = Some(Slider::Volume);
        let back: ControlModel = wire::decode(&wire::encode(&model).unwrap()).unwrap();
        assert_eq!(back, model);
    }

    #[test]
    fn an_older_server_leaves_the_rest_as_it_was() {
        #[derive(Serialize)]
        struct Old {
            night: bool,
        }
        let model: ControlModel = wire::decode(&wire::encode(&Old { night: true }).unwrap()).unwrap();
        assert!(model.night && model.motion && model.screens == 1);
    }
}
