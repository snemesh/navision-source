// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The motion vocabulary: every movement in NovaOS is one of these named
//! roles — a window coming in, a panel growing out of its pill, a button
//! let go — and a module asks for its role instead of keeping numbers of
//! its own. A role is a spring for the shape (where it is, how big) and a
//! timed fade for what must not overshoot (opacity, light), after SwiftUI:
//! the shape on a spring that keeps its speed when retargeted, opacity on a
//! curve. With «Меньше движения» every role behaves alike, as macOS
//! «Reduce motion» does: nothing moves or grows, the shape is where it goes
//! at once and the change dissolves in [`Fade::DISSOLVE`].
//!
//! The table of roles, their numbers and where they come from is
//! `docs/MOTION.md`.

use crate::{Animated, CubicBezier, Spring, Tween};

/// Opacity or light easing in a set time along a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    pub secs: f32,
    pub curve: CubicBezier,
}

impl Fade {
    /// Coming in: 200 ms, the kit's «Появление» `cubic-bezier(.2, .8, .2, 1)`.
    pub const APPEAR: Fade = Fade { secs: 0.2, curve: CubicBezier::ENTER };
    /// Going away: 160 ms, the kit's «Исчезновение» `cubic-bezier(.4, 0, 1, 1)`.
    pub const VANISH: Fade = Fade { secs: 0.16, curve: CubicBezier::LEAVE };
    /// What every role does with «Меньше движения»: a 120 ms cross-dissolve.
    pub const DISSOLVE: Fade = Fade { secs: 0.12, curve: CubicBezier::EASE };

    /// Ease `t` to `to` on this fade.
    pub fn run(self, t: &mut Tween, to: f32) {
        t.set_target(to, self.secs, self.curve);
    }
}

/// A named movement: the spring its shape moves on and how its opacity fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Role {
    pub spring: Spring,
    pub fade: Fade,
}

impl Role {
    /// «Появление окна»: grows in from 94 %, rising 10 px.
    pub const WINDOW_OPEN: Role = Role { spring: Spring::STANDARD, fade: Fade::APPEAR };
    /// «Закрытие окна»: shrinks to 96 % without overshoot as it fades.
    pub const WINDOW_CLOSE: Role = Role { spring: Spring::EXIT, fade: Fade { secs: 0.18, curve: CubicBezier::LEAVE } };
    /// «Перенос между местами»: a window a layout moved glides to its place.
    pub const GLIDE: Role = Role { spring: Spring::STANDARD, fade: Fade::APPEAR };
    /// «Фокус»: a frame lighting up as it takes the keyboard (CSS `ease`, 150 ms).
    pub const FOCUS: Role = Role { spring: Spring::FOCUS, fade: Fade { secs: 0.15, curve: CubicBezier::EASE } };
    /// «В Док»: a window flying into its dock icon, as macOS's «Масштаб».
    pub const MINIMIZE: Role = Role { spring: Spring::MINIMIZE, fade: Fade::VANISH };
    /// «Из Дока»: back out of the icon onto its place, a little faster.
    pub const RESTORE: Role = Role { spring: Spring::RESTORE, fade: Fade::APPEAR };
    /// «Панель выезжает»: the control centre or the command bar growing
    /// out of its pill, a sheet out of its tile.
    pub const PANEL_OPEN: Role = Role { spring: Spring::MORPH, fade: Fade::APPEAR };
    /// «Панель уходит»: back into its pill, without overshoot.
    pub const PANEL_CLOSE: Role = Role { spring: Spring::EXIT, fade: Fade::VANISH };
    /// «Диалог / меню»: a dialog or a menu popping in over its window.
    pub const POPOVER: Role = Role { spring: Spring::SNAPPY, fade: Fade::APPEAR };
    /// «Нажатие»: a button going in under the finger.
    pub const PRESS: Role = Role { spring: Spring::FOCUS, fade: Fade { secs: 0.09, curve: CubicBezier::EASE_OUT } };
    /// «Отпускание»: a button let go springs back past rest.
    pub const RELEASE: Role = Role { spring: Spring::BOUNCE, fade: Fade { secs: 0.46, curve: CubicBezier::EASE_OUT } };
    /// «Выбор»: a segment's plate sliding to the next choice.
    pub const SEGMENT: Role = Role { spring: Spring::SEGMENT, fade: Fade::DISSOLVE };
    /// «Указатель выбора»: a keyboard ring or a selected row's plate moving on.
    pub const SELECTION: Role = Role { spring: Spring::FOCUS, fade: Fade { secs: 0.12, curve: CubicBezier::ENTER } };
    /// «Док возвращается»: the dock or the bar's pills coming back.
    pub const CHROME_BACK: Role = Role { spring: Spring::STANDARD, fade: Fade { secs: 0.2, curve: CubicBezier::EASE } };
    /// «Док уходит»: the dock sliding out of sight.
    pub const CHROME_AWAY: Role = Role { spring: Spring::EXIT, fade: Fade::VANISH };
    /// «Сообщение»: a toast or a key's indicator coming in.
    pub const NOTICE_IN: Role = Role { spring: Spring::STANDARD, fade: Fade { secs: 0.22, curve: CubicBezier::ENTER } };
    /// «Сообщение уходит»: it fades as it sinks back.
    pub const NOTICE_OUT: Role = Role { spring: Spring::SETTLE, fade: Fade { secs: 0.35, curve: CubicBezier::EASE } };
    /// «Смена стола»: a desktop sliding in, or following a swipe once let go.
    /// With less motion the desktops cross-dissolve instead.
    pub const DESK: Role = Role { spring: Spring::DESK, fade: Fade::DISSOLVE };
    /// «Увеличение Дока»: the dock's icons growing as the pointer comes over
    /// it, and back as it leaves: `.smooth` at 0.2 s, no overshoot, about
    /// as quick as macOS's. Along the dock the icons follow the pointer
    /// itself, at once; only the amount is on the spring. With less motion
    /// nothing grows at all.
    pub const MAGNIFY: Role = Role { spring: Spring::new(0.2, 0.0), fade: Fade::DISSOLVE };
    /// «Уровень»: a bar running to a new value (the volume, the brightness).
    pub const LEVEL: Role = Role { spring: Spring::FOCUS, fade: Fade::DISSOLVE };

    /// The shape of `a` heads for `to` on this role's spring, keeping its
    /// speed; with less motion (`motion` off) it is there at once.
    pub fn go(self, a: &mut Animated, to: f32, motion: bool) {
        a.set_spring(self.spring);
        if motion {
            a.set_target(to);
        } else {
            a.snap(to);
        }
    }

    /// The opacity `t` heads for `to` on this role's fade; with less
    /// motion it dissolves, as everything does.
    pub fn fade_to(self, t: &mut Tween, to: f32, motion: bool) {
        self.fade(motion).run(t, to);
    }

    /// The fade this role uses, or the dissolve with less motion.
    pub fn fade(self, motion: bool) -> Fade {
        if motion { self.fade } else { Fade::DISSOLVE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_less_motion_every_role_jumps_its_shape_and_dissolves() {
        for role in [Role::WINDOW_OPEN, Role::PANEL_OPEN, Role::MINIMIZE, Role::NOTICE_IN, Role::RELEASE] {
            let mut a = Animated::new(0.0, Spring::STANDARD);
            role.go(&mut a, 1.0, false);
            assert!(a.is_settled() && a.value() == 1.0, "{role:?}");
            let mut t = Tween::new(0.0);
            role.fade_to(&mut t, 1.0, false);
            assert!(t.step(0.06) && t.value() > 0.0 && t.value() < 1.0);
            assert!(!t.step(0.061), "gone in 120 ms");
        }
    }

    #[test]
    fn a_role_turned_back_keeps_its_speed() {
        let mut a = Animated::new(0.0, Spring::STANDARD);
        Role::PANEL_OPEN.go(&mut a, 1.0, true);
        a.step(0.08);
        let (at, v) = (a.value(), a.velocity());
        Role::PANEL_CLOSE.go(&mut a, 0.0, true);
        assert_eq!((a.value(), a.velocity()), (at, v), "no jump in place or speed");
        assert_eq!(a.target(), 0.0);
    }
}
