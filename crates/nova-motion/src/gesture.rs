// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A gesture as it travels over IPC, and the one call that turns it into a schedule.

use serde::{Deserialize, Serialize};

use crate::{
    click, drag, move_to, press_keys, scroll, swipe, type_text, Button, Point, Profile, Rng, Size, Step,
};

fn one() -> u32 {
    1
}

fn three() -> u32 {
    3
}

/// What the agent's hands should do. The pointer starts wherever it is now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gesture {
    Move {
        to: Point,
        #[serde(default)]
        target: Size,
    },
    Click {
        at: Point,
        #[serde(default)]
        target: Size,
        #[serde(default)]
        button: Button,
        #[serde(default = "one")]
        count: u32,
    },
    Drag {
        from: Point,
        to: Point,
        #[serde(default)]
        button: Button,
    },
    Scroll {
        at: Point,
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
        #[serde(default)]
        smooth: bool,
    },
    Type {
        text: String,
    },
    Keys {
        combo: String,
    },
    /// A swipe of `fingers` on a touchpad by `dx`/`dy` touchpad units
    /// (about 400 to a desktop): three or four fingers sideways slide the
    /// desktops. `flick` leaves the pad still speeding up. The pointer
    /// stays where it is.
    Swipe {
        #[serde(default = "three")]
        fingers: u32,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
        #[serde(default)]
        flick: bool,
        /// How long the fingers take, ms; by default as a hand at the
        /// profile's pace (about a quarter second for a desktop).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
    },
}

/// Schedule `gesture` for a pointer currently at `pointer`.
pub fn plan(gesture: &Gesture, pointer: Point, profile: &Profile, seed: u64) -> Vec<Step> {
    let rng = &mut Rng::new(seed);
    match gesture {
        Gesture::Move { to, target } => move_to(pointer, *to, *target, profile, rng),
        Gesture::Click {
            at,
            target,
            button,
            count,
        } => click(pointer, *at, *target, *button, *count, profile, rng),
        Gesture::Drag { from, to, button } => drag(pointer, *from, *to, *button, profile, rng),
        Gesture::Scroll { at, dx, dy, smooth } => {
            scroll(pointer, *at, *dx, *dy, *smooth, profile, rng)
        }
        Gesture::Type { text } => type_text(text, profile, rng),
        Gesture::Keys { combo } => press_keys(combo, profile, rng),
        Gesture::Swipe { fingers, dx, dy, flick, ms } => swipe(*fingers, *dx, *dy, *flick, *ms, profile, rng),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;

    #[test]
    fn parses_json_with_defaults_and_plans() {
        let g: Gesture = serde_json::from_str(r#"{"kind":"click","at":{"x":10,"y":20}}"#).unwrap();
        assert_eq!(
            g,
            Gesture::Click {
                at: Point::new(10.0, 20.0),
                target: Size::POINT,
                button: Button::Left,
                count: 1
            }
        );
        let steps = plan(&g, Point::new(300.0, 300.0), &Profile::normal(), 7);
        assert_eq!(
            steps,
            plan(&g, Point::new(300.0, 300.0), &Profile::normal(), 7)
        );
        assert_eq!(steps.last().unwrap().action, Action::Release(Button::Left));
        let keys: Gesture = serde_json::from_str(r#"{"kind":"keys","combo":"ctrl+s"}"#).unwrap();
        assert_eq!(
            plan(&keys, Point::default(), &Profile::instant(), 0).len(),
            4
        );
        let swipe: Gesture = serde_json::from_str(r#"{"kind":"swipe","dx":-400}"#).unwrap();
        assert_eq!(swipe, Gesture::Swipe { fingers: 3, dx: -400.0, dy: 0.0, flick: false, ms: None });
    }
}
