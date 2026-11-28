// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The night mode's warm layer and the software brightness: one element on
//! top of every output's frame that multiplies what is under it by a colour,
//! as the kit's `mix-blend-mode: multiply` does — warm at night (blue goes
//! first, black stays black), grey for a monitor that does not answer DDC/CI.
//! The warmth fades in over 600 ms ease-out and out over 450 ms ease-in-out
//! (the kit's «Тёплый слой») on the frame clock. At rest it only costs its
//! share of the damage redrawn anyway; like the screenshot overlay it stays
//! out of screenshots and screen sharing.

use crate::frame::clock::Redraw;
use crate::{frame::clock::Motion, state::NovaState};
use nova_anim::{CubicBezier, Tween};
use nova_theme::Color;
use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{ffi, GlesError, GlesFrame, GlesRenderer},
        utils::CommitCounter,
        Color32F,
    },
    utils::{Buffer, Physical, Rectangle, Scale},
};
use std::time::Instant;

/// The kit's warm layer: in over 600 ms, out over 450 ms.
const IN: f32 = 0.6;
const OUT: f32 = 0.45;
/// The kit's dimmer at the slider's bottom: black at 45 %.
const DIM: f32 = 0.45;

pub struct Night {
    /// How warm, 0 to 1.
    level: Tween,
    last: Option<Instant>,
    /// What the layer multiplies by now, and its count of changes.
    factor: [f32; 3],
    commit: CommitCounter,
    id: Id,
}

impl Night {
    /// At start the layer is where settings left it, without a fade.
    pub fn new(on: bool) -> Self {
        Self { level: Tween::new(if on { 1.0 } else { 0.0 }), last: None, factor: [1.0; 3], commit: CommitCounter::default(), id: Id::new() }
    }
}

/// What a frame is multiplied by: the warm colour at `level` of its strength,
/// times the dimming of a software brightness of `percent`.
pub fn factor(level: f32, warm: Color, percent: u8) -> [f32; 3] {
    let dim = 1.0 - DIM * (100.0 - f32::from(percent.min(100))) / 100.0;
    let k = (level * warm.a).clamp(0.0, 1.0);
    [warm.r, warm.g, warm.b].map(|c| (1.0 - k * (1.0 - c)) * dim)
}

impl NovaState {
    /// The night mode on or off: the warmth eases in or out.
    pub fn night_to(&mut self, on: bool) {
        let to = if on { 1.0 } else { 0.0 };
        if self.settings.motion() {
            let (secs, curve) = if on { (IN, CubicBezier::EASE_OUT) } else { (OUT, CubicBezier::EASE_IN_OUT) };
            self.night.level.set_target(to, secs, curve);
        } else {
            self.night.level.snap(to);
        }
        self.night.last = Some(Instant::now());
        self.night_tick(Instant::now());
    }

    /// After dispatch: the warmth moves on, a frame per vblank while it does;
    /// a new factor redraws every output.
    pub fn night_tick(&mut self, now: Instant) {
        let dt = nova_anim::clock::since(self.night.last, now);
        self.night.last = Some(now);
        let moving = self.night.level.step(dt);
        let warm = self.shell.theme().palette(self.shell.mode()).warm;
        let f = factor(self.night.level.value(), warm, self.soft_brightness());
        if f != self.night.factor {
            self.night.factor = f;
            self.night.commit.increment();
            self.frame.redraw(Redraw::Look);
        }
        self.frame.animate(Motion::Night, moving);
    }

    /// The layer over an output of `size` physical pixels; none while it
    /// would change nothing.
    pub fn tint_element(&self, size: (i32, i32)) -> Option<TintElement> {
        (self.night.factor != [1.0; 3]).then(|| TintElement {
            id: self.night.id.clone(),
            commit: self.night.commit,
            area: Rectangle::from_size(size.into()),
            factor: self.night.factor,
        })
    }
}

/// A full-output quad whose colour multiplies the frame under it.
#[derive(Debug, Clone)]
pub struct TintElement {
    id: Id,
    commit: CommitCounter,
    area: Rectangle<i32, Physical>,
    factor: [f32; 3],
}

impl Element for TintElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((self.area.size.w as f64, self.area.size.h as f64).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.area
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for TintElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let [r, g, b] = self.factor;
        // Source × destination: the frame multiplied by the colour. Not quite
        // opaque, so the solid fill keeps blending on.
        // SAFETY: plain GL state changes on the frame's current context, put back after.
        frame.with_context(|gl| unsafe { gl.BlendFunc(ffi::DST_COLOR, ffi::ZERO) })?;
        let drawn = GlesFrame::draw_solid(frame, dst, damage, Color32F::new(r, g, b, 0.999));
        frame.with_context(|gl| unsafe { gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA) })?;
        drawn
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WARM: Color = Color::rgba(1.0, 140.0 / 255.0, 60.0 / 255.0, 0.17);

    #[test]
    fn warmth_takes_blue_first_and_leaves_red() {
        let [r, g, b] = factor(1.0, WARM, 100);
        assert_eq!(r, 1.0);
        assert!((g - 0.923).abs() < 0.001 && (b - 0.870).abs() < 0.001, "{g} {b}");
        assert_eq!(factor(0.0, WARM, 100), [1.0; 3], "off: nothing to multiply");
    }

    #[test]
    fn software_brightness_dims_as_the_kit() {
        assert_eq!(factor(0.0, WARM, 0), [0.55; 3], "the slider's bottom: 45 % darker");
        let [r, ..] = factor(0.0, WARM, 50);
        assert!((r - 0.775).abs() < 1e-6);
        let [r, g, _] = factor(1.0, WARM, 0);
        assert!((r - 0.55).abs() < 1e-6 && g < r, "both at once multiply");
    }
}
