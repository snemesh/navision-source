// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Under a turn the subscription's limit stopped, when the service goes on
//! by itself: «Продолжу в 15:01» and «Отменить» ([`nova_brain::resume`]).
//! It takes the place of «Повторить»: a retry now would only meet the limit.

use super::super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{button::Size, Button, Icon};

/// The line's height under the rows.
pub(super) fn height() -> f32 {
    Size::S.height() + 12.0
}

/// The line at `x`, `y`: going on at `at` (unix ms).
pub(super) fn line(b: &mut B, at: i64, x: f32, y: f32, m: &mut dyn Measure) {
    let clock = super::super::sidebar::clock();
    let said = nova_brain::resume::said(at, clock.now_ms, clock.offset_s);
    let h = Size::S.height();
    let style = b.ts(13.0, 500, b.text2());
    b.icon(RectF::new(x, y + (h - 14.0) / 2.0, 14.0, 14.0), Icon::Clock, b.text2());
    let text_x = x + 14.0 + 7.0;
    let w = m.text_width(&said, &style);
    b.hit(RectF::new(text_x, y, w, h), BrainAction::Said(said.clone()));
    b.line(text_x, y, h, said, style);
    b.button("resume-cancel", text_x + w + 12.0, y, Button::new(crate::words::access::cancel_resume(), Size::S), BrainAction::CancelResume, m);
}
