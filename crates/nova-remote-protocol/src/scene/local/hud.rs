// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The indicator of a key that changed the system (the volume, the
//! brightness, the player), drawn by the client: the server says what it
//! says and when the last key came; the client brings it in, runs its bar
//! to each level and fades it on its own clock (`nova_shell_live::Hud`), as
//! the compositor does.

use nova_anim::RectF;
use nova_paint::Icon;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudModel {
    /// What the key changed, named by the server: another kind takes the
    /// indicator's place and its bar does not run from the other's level.
    pub kind: String,
    /// The last key's moment as the server numbers them: a new one keeps
    /// the indicator longer and brings a fading one back.
    pub touched: u64,
    pub icon: Icon,
    pub label: String,
    pub detail: String,
    pub value: String,
    /// The level its bar runs to, 0 to 1; none without a bar.
    pub level: Option<f32>,
    pub faint: bool,
    /// It stands at the very top: a focused fullscreen window hid the bar.
    pub top: bool,
    /// The part of the screen the shell is laid out in (logical points of the screen).
    pub zone: RectF,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::local::{Draws, Model, Part};
    use crate::wire;

    #[test]
    fn an_indicator_goes_as_its_model() {
        let model = Model::Hud(HudModel {
            kind: "Volume".into(),
            touched: 7,
            icon: Icon::Volume,
            label: "HyperX QuadCast".into(),
            detail: String::new(),
            value: "65".into(),
            level: Some(0.65),
            faint: false,
            top: false,
            zone: RectF::new(0.0, 32.0, 1280.0, 768.0),
        });
        assert_eq!(model.part(), Part::Hud);
        assert_eq!(wire::decode::<Model>(&wire::encode(&model).unwrap()).unwrap(), model);
        assert!(Draws::ALL.asks(Part::Hud) && !Draws::default().asks(Part::Hud));
    }
}
