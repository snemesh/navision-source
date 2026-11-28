// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The modifiers sticky keys hold (Settings → Клавиатура → «Залипание и
//! повторы»), as macOS shows them: their symbols in a glass capsule at the
//! top right, under the bar — a latched one as a keycap, a locked one on
//! the accent. Under the indicator of a key while that shows. It stands
//! still: drawn while something sticks, gone with the next frame after.

use super::*;

const H: f32 = 44.0;
const RADIUS: f32 = 22.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
/// Below the indicator of a key, when it shows.
const UNDER_HUD: f32 = 8.0;

/// Where the capsule of `w` stands.
fn rect(c: &Ctx, w: f32, under_hud: bool) -> RectF {
    let z = c.input.zone;
    let sh = c.shell();
    let fullscreen = hud_top(c.input.windows);
    let mut y = if fullscreen { z.y + sh.screen_inset } else { control_rect(z, &sh).y };
    if under_hud {
        y += hud::H + UNDER_HUD;
    }
    RectF::new((z.x + z.w - sh.screen_inset - w).max(z.x + sh.screen_inset), y, w, H)
}

/// `keys`: each modifier's symbol and whether it is locked.
pub(super) fn stuck_keys(c: &mut Ctx, keys: &[(&str, bool)], m: &mut dyn Measure) {
    if keys.is_empty() {
        return;
    }
    let widths: Vec<f32> = keys.iter().map(|(k, _)| keycap::kbd_width(c, k, m)).collect();
    let w = widths.iter().sum::<f32>() + GAP * (keys.len() - 1) as f32 + 2.0 * PAD;
    let under = c.input.hud.as_ref().is_some_and(|h| h.shown > 0.0);
    let r = rect(c, w, under);
    c.glass_pane("stuck-keys", r, RADIUS, &c.glass_drops());
    let mut x = r.x + PAD;
    let y = r.y + (H - Size::S.height()) / 2.0;
    for (i, ((label, locked), kw)) in keys.iter().zip(widths).enumerate() {
        let id = format!("stuck-key-{i}");
        if *locked {
            let cap = RectF::new(x, y, kw, Size::S.height());
            c.plate(&id, cap, c.gradient(cap.h / 2.0, c.accent()));
            let st = c.ts(12.0, 600, c.on_accent());
            let tw = m.text_width(label, &st);
            c.text((x + (kw - tw) / 2.0, y + (cap.h - 12.0 * 1.3) / 2.0 - 0.5), *label, st);
        } else {
            keycap::kbd(c, id, x, y, label, m);
        }
        x += kw + GAP;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;

    #[test]
    fn it_shows_what_sticks_at_the_top_right() {
        let t = theme();
        let keys: &[(&str, bool)] = &[("⌃", false), ("⇧", true)];
        let s = build(&ShellInput { stuck_keys: keys, ..input(&t, &[]) }, &mut Mono);
        let pane = plate(&s, "stuck-keys").expect("the capsule");
        let cc = control_rect(RectF::new(0.0, 0.0, 1920.0, 1080.0), &t.shell);
        assert_eq!(pane.x + pane.w, cc.x + cc.w, "its right edge on the control centre's");
        assert!(texts(&s).contains(&"⌃") && texts(&s).contains(&"⇧"));
        assert!(plate(&s, "stuck-key-1").is_some(), "the locked one on the accent");
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "stuck-keys").is_none(), "nothing sticks: nothing shows");
    }

    #[test]
    fn it_goes_under_the_indicator_of_a_key() {
        let t = theme();
        let keys: &[(&str, bool)] = &[("⌘", false)];
        let hud = HudView { icon: Icon::Volume, label: "Звук", detail: "", value: "50", level: Some(0.5), faint: false, shown: 1.0, top: None };
        let alone = build(&ShellInput { stuck_keys: keys, ..input(&t, &[]) }, &mut Mono);
        let under = build(&ShellInput { stuck_keys: keys, hud: Some(hud), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&under, "stuck-keys").unwrap().y >= plate(&under, "hud").unwrap().y + plate(&under, "hud").unwrap().h);
        assert!(plate(&alone, "stuck-keys").unwrap().y < plate(&under, "stuck-keys").unwrap().y);
    }
}
