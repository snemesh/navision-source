// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Vox orb over the dock while dictating, with its caption.

use super::*;

pub(super) fn voice_orb(c: &mut Ctx, m: &mut dyn Measure) {
    let view = c.input.voice_orb;
    if view.phase == OrbPhase::Hidden { return; }
    // Over the dock, wherever exclusive zones put it.
    let z = c.input.zone;
    let (left, right) = (z.x + 12.0, z.x + z.w - 12.0);
    // Original Vox HUD: a 130px transparent orb at bottom right, above its caption.
    let dock_top = z.y + z.h - c.input.theme.shell.dock_bottom - c.input.theme.shell.dock_height;
    let size = 130.0f32.min((z.w - 24.0).max(32.0)).min((dock_top - z.y - 102.0).max(32.0));
    let center = z.x + (z.w - 138.0).max(z.w / 2.0);
    let rect = RectF::new((center - size / 2.0).clamp(left, (right - size).max(left)), (dock_top-size-54.0).max(z.y + 48.0), size, size);
    c.prims.push(Prim::Orb { rect, view });
    let listening;
    let caption = match view.phase {
        OrbPhase::Connecting => "Подключение…",
        OrbPhase::Recording => {
            listening = nova_words::keys::caption("Слушаю · правый ⌘ — завершить", c.input.mac_keys);
            &listening
        }
        OrbPhase::Processing => "Распознаю…",
        OrbPhase::Success => "",
        _ => c.input.voice_caption,
    };
    if caption.is_empty() { return; }
    let st = c.ts(12.0, 500, c.text_color());
    let max_width = (z.w - 40.0).min(330.0);
    let text = m.ellipsize(caption, max_width - 28.0, &st);
    let w = (m.text_width(&text, &st) + 28.0).min(max_width);
    let r = RectF::new((rect.x+size/2.0-w/2.0).clamp(left, (right-w).max(left)), rect.y+size+8.0, w, 34.0);
    let mut style = c.chip(14.0);
    if view.phase == OrbPhase::Error { style.ring = c.input.theme.accent.error.with_alpha(0.75); }
    c.raised("vox-caption", r, style, &c.chip_drops());
    c.text((r.x+14.0,r.y+9.0),text,st);
}
