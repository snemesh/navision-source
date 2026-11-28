// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A toast: a short message in a glass capsule over the dock (prototype
//! `#toast`), e.g. that a dock item has no app behind it yet.

use super::*;

/// Height of the capsule: 12 px text, padding 10 px.
const H: f32 = 36.0;
/// It slides up this far as it comes in.
const SLIDE: f32 = 8.0;

/// `text` above the dock, `shown` (0 to 1) of the way in.
pub(super) fn toast(c: &mut Ctx, text: &str, shown: f32, m: &mut dyn Measure) {
    let z = c.input.zone;
    let sh = c.shell();
    let st = c.ts(12.0, 500, c.text_color());
    let text = m.ellipsize(text, (z.w - 32.0 - 36.0).max(0.0), &st);
    let w = m.text_width(&text, &st) + 36.0;
    // `bottom: 90px` over a dock 12 px from the bottom.
    let bottom = z.y + z.h - sh.dock_bottom - sh.dock_height - 6.0 + SLIDE * (1.0 - shown.clamp(0.0, 1.0));
    let r = RectF::new((z.x + (z.w - w) / 2.0).round(), (bottom - H).round(), w, H);
    c.glass_pane("toast", r, H / 2.0, &c.glass_drops());
    c.text((r.x + 18.0, r.y + (H - 12.0 * 1.3) / 2.0), text, st);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;

    #[test]
    fn a_toast_sits_over_the_dock_and_slides_in() {
        let t = theme();
        let s = build(&ShellInput { toast: Some(("Редактор: появится в следующих версиях", 1.0)), ..input(&t, &[]) }, &mut Mono);
        let toast = plate(&s, "toast").expect("toast plate");
        let dock = plate(&s, "dock").unwrap();
        assert!(toast.y + toast.h <= dock.y, "over the dock");
        assert!((toast.x + toast.w / 2.0 - (dock.x + dock.w / 2.0)).abs() < 1.0, "centered with it");
        assert!(texts(&s).contains(&"Редактор: появится в следующих версиях"));
        let coming = build(&ShellInput { toast: Some(("…", 0.0)), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&coming, "toast").unwrap().y > toast.y, "it rises as it comes in");
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "toast").is_none());
    }
}
