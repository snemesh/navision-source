// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Segment plates sliding to a new choice, on the compositor's side: every
//! scene drawn says which segment of each control is chosen
//! (`nova_shell_ui::Scene::slides`); a plate whose choice moved slides there
//! on the frame clock ([`nova_paint::Slides`], `Motion::Segment`), and every
//! scene draws each plate where it is.

use crate::{frame::clock::Motion, state::NovaState};
use nova_core::OutputId;
use nova_paint::{SlideAt, Slides};
use nova_shell_ui::Scene;
use std::time::Instant;

/// The plates of every output's segments, by output and control id.
pub type Segments = Slides<(OutputId, String)>;

impl NovaState {
    /// `output` drew `scene`: plates whose choice moved set off, and those
    /// of segments no longer drawn there are forgotten.
    pub(crate) fn segments_drawn(&mut self, output: OutputId, scene: &Scene) {
        let (now, motion) = (Instant::now(), self.settings.motion());
        let s = self.shell.segments_mut();
        s.keep(|(o, id)| *o != output || scene.slides.iter().any(|(k, _)| k == id));
        let mut set_off = false;
        for (id, chosen) in &scene.slides {
            set_off |= s.aim((output, id.clone()), *chosen, now, motion);
        }
        if set_off {
            let at = self.outputs_where(self.shell.segments().moving().map(|(o, _)| *o));
            self.frame.animate_on(Motion::Segment, at, true);
        }
    }

    /// After dispatch: plates on their way move a frame per vblank; at rest
    /// this costs a look at each control's plate.
    pub fn segments_tick(&mut self, now: Instant) {
        let moving = self.shell.segments_mut().tick(now);
        let at = self.outputs_where(self.shell.segments().moving().map(|(o, _)| *o));
        self.frame.animate_on(Motion::Segment, at, moving);
    }

    /// Where the plates of `output`'s segments are, for its scene.
    pub fn segment_view(&self, output: OutputId) -> Vec<(String, SlideAt)> {
        self.shell.segments().view().into_iter().filter(|((o, _), _)| *o == output).map(|((_, id), look)| (id, look)).collect()
    }
}
