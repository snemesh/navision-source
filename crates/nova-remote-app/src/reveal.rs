// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new theme opening over the old one on this side, as NovaOS opens it:
//! the server tells that a theme changed and where it opens from
//! ([`RevealModel`]); the window's last frame, in the old theme, is kept
//! (`Gpu::keep_old`) and drawn over the new one outside a circle that
//! grows on this side's clock ([`nova_shell_live::reveal`]), or fading
//! with less motion. A frame per vblank only while it opens.

use nova_remote_protocol::scene::local::RevealModel;
use nova_render_wgpu::Uncover;
use nova_shell_live::reveal::{Mask, Origin, Reveal};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct Opening {
    now: Option<(Reveal, Instant)>,
}

impl Opening {
    /// A theme changed: it opens from where the server said, from as far
    /// into it as the server was (`told.ago_ms`, motion time) at `now`;
    /// this side's clock counts on from `now`.
    pub fn start(&mut self, told: RevealModel, motion: bool, now: Instant) {
        let origin = Origin { x: told.x, y: told.y, r0: told.r0 };
        let mut reveal = Reveal::new(origin, told.secs, motion);
        reveal.step(told.ago_ms as f32 / 1000.0);
        self.now = Some((reveal, now));
    }

    /// How much of the old theme is still drawn over the new one at `now`
    /// on a screen of `size` points at `scale`; `None` once it is open.
    pub fn uncover(&mut self, size: (f32, f32), scale: f64, now: Instant) -> Option<Uncover> {
        let (reveal, last) = self.now.as_mut()?;
        reveal.step(nova_anim::clock::between(*last, now));
        *last = now;
        if reveal.is_done() {
            self.now = None;
            return None;
        }
        let s = scale as f32;
        Some(match reveal.mask((0.0, 0.0, size.0, size.1)) {
            Mask::Circle { x, y, radius } => Uncover::Circle { x: x * s, y: y * s, radius: radius * s },
            Mask::Fade(alpha) => Uncover::Fade(alpha),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const TOLD: RevealModel = RevealModel { serial: 1, x: 1000.0, y: 30.0, r0: 12.0, secs: 0.42, ago_ms: 0 };

    #[test]
    fn the_new_theme_opens_from_the_button_on_this_clock() {
        let (mut o, t0) = (Opening::default(), Instant::now());
        assert_eq!(o.uncover((1280.0, 800.0), 2.0, t0), None, "nothing opening");
        o.start(TOLD, true, t0);
        assert_eq!(o.uncover((1280.0, 800.0), 2.0, t0), Some(Uncover::Circle { x: 2000.0, y: 60.0, radius: 24.0 }), "from the button, in physical px");
        let Some(Uncover::Circle { radius, .. }) = o.uncover((1280.0, 800.0), 2.0, t0 + Duration::from_millis(200)) else { panic!() };
        assert!(radius > 24.0, "{radius}");
        assert_eq!(o.uncover((1280.0, 800.0), 2.0, t0 + Duration::from_millis(500)), None, "open: the old frame goes");
        assert_eq!(o.uncover((1280.0, 800.0), 2.0, t0 + Duration::from_millis(516)), None);
    }

    #[test]
    fn with_less_motion_the_old_theme_fades() {
        let (mut o, t0) = (Opening::default(), Instant::now());
        o.start(TOLD, false, t0);
        assert_eq!(o.uncover((1280.0, 800.0), 1.0, t0), Some(Uncover::Fade(1.0)));
        let Some(Uncover::Fade(a)) = o.uncover((1280.0, 800.0), 1.0, t0 + Duration::from_millis(100)) else { panic!() };
        assert!(a > 0.0 && a < 1.0, "{a}");
    }
}
