// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's picture cut by a circle: a new tab's screen opening over the
//! tab before it (`nova_shell_live::windows::tab_reveal`), as nova-comp
//! cuts the apps' surfaces (`render/tab_reveal.rs`, `Painter::circle`).

/// A circle that cuts a [`crate::Surface`]: logical px of the screen, as
/// its `rect`; `inside`: only what is inside it shows (the new tab's
/// screen), else only what is outside it (the screen before).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabMask {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub inside: bool,
}

/// The cut as `image.wgsl` reads it: the circle in physical px of the
/// canvas, and which side shows (1 inside, -1 outside, 0 no cut).
pub(crate) fn data(mask: Option<TabMask>, scale: f64) -> [f32; 4] {
    let Some(m) = mask else { return [0.0; 4] };
    let s = scale as f32;
    [m.x * s, m.y * s, m.radius * s, if m.inside { 1.0 } else { -1.0 }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_is_in_physical_px_with_its_side() {
        let m = TabMask { x: 10.0, y: 20.0, radius: 5.0, inside: false };
        assert_eq!(data(Some(m), 2.0), [20.0, 40.0, 10.0, -1.0]);
        assert_eq!(data(Some(TabMask { inside: true, ..m }), 1.0)[3], 1.0);
        assert_eq!(data(None, 2.0), [0.0; 4], "no cut");
    }
}
