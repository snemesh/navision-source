// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A running job's line where a card has no volume to put it under (an
//! empty disk being restored from an image): its name, progress with rate
//! and time left, «Отменить» and the bar, as the volume card draws them.

use super::{Act, D};
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::Job;
use nova_paint::button::Size;
use nova_paint::{PlateStyle, Tint};

/// How tall [`row`] is.
pub(super) const H: f32 = 30.0;

/// `j`'s line in `w` from (`x`, `y`).
pub(super) fn row(d: &mut D, j: &Job, x: f32, y: f32, w: f32, m: &mut dyn Measure) {
    let jl = d.ts(12.5, 600, d.ink());
    d.line(x, y, 18.0, words::job(&j.operation), jl);
    let pct = crate::image_words::progress(j);
    let ps = d.ts(12.5, 500, d.ink2());
    let mut right = x + w;
    if j.cancelable {
        let bw = d.button_w("Отменить", Size::S, false, m);
        right -= bw;
        d.button(right, y - 5.0, "Отменить", Size::S, None, Tint::Clear, Act::CancelJob(j.id.clone()), m);
        right -= 10.0;
    }
    let pw = m.text_width(&pct, &ps);
    d.line(right - pw, y, 18.0, pct, ps);
    let bar = RectF::new(x, y + 24.0, w, 6.0);
    let track = d.p.track;
    d.fill("job", bar, 3.0, track);
    if let Some(p) = j.progress {
        let style = PlateStyle { across: true, ..PlateStyle::fill(3.0, d.acc[0], d.acc[1]) };
        d.plate("job-fill", RectF::new(bar.x, bar.y, (bar.w * p as f32).max(6.0), 6.0), style);
    }
}
