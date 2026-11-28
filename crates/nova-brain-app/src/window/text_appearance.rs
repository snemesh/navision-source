// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Adapter between service intake, appearance settings and the paint-only clock.
use super::BrainWindow;
use nova_app::Look;
use std::time::Instant;

impl BrainWindow {
    pub(super) fn text_appearance_received(&mut self, now: Instant) {
        self.rows.appearance.received(&self.app, now, self.settings.look().text_appearance);
    }

    pub(super) fn text_appearance_frame(&mut self, look: &Look<'_>) {
        let choice = self.settings.look().text_appearance;
        self.rows.appearance.frame(self.app.current, look.now, choice, look.motion);
        self.text_appearance_received(look.now);
    }
}
