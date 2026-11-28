// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The glass indicator of a key that changed the system — the volume, the
//! brightness, the player, «Не беспокоить» — under the right pill, where the
//! control centre opens, as macOS shows it: the icon on an accent disc, a
//! line with its value, and under it the level's bar or a second line. It
//! comes down into place as it shows and fades as it goes.

use super::*;

pub const W: f32 = 300.0;
pub(super) const H: f32 = 64.0;
const RADIUS: f32 = 22.0;
const PAD: f32 = 14.0;
const DISC: f32 = 36.0;
const ICON: f32 = 18.0;
const BAR: f32 = 6.0;
/// It comes down this far, and grows from this much of its size.
const SLIDE: f32 = 10.0;
const GROW: f32 = 0.94;
/// The bar of a muted sound, as a dead slider.
const FAINT: f32 = 0.45;

/// What the indicator shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudView<'a> {
    pub icon: Icon,
    pub label: &'a str,
    /// The second line, when there is no bar (the artist of a track).
    pub detail: &'a str,
    /// At the line's right end («65», «Пауза»).
    pub value: &'a str,
    /// The level's bar, 0 to 1.
    pub level: Option<f32>,
    /// The icon on a plain disc and the bar faint: sound or «Не беспокоить» off.
    pub faint: bool,
    /// How far in it is, 0 to 1.
    pub shown: f32,
    /// It stands at the very top, where a focused fullscreen window hid
    /// the bar; `None`: as the scene's windows say ([`hud_top`]). Said
    /// outright by a Remote Navision client, which draws it with no windows.
    pub top: Option<bool>,
}

/// Whether the indicator stands at the very top over `windows`: a focused
/// fullscreen window hides the bar.
pub fn hud_top(windows: &[WinInfo]) -> bool {
    windows.iter().any(|w| w.fullscreen && w.focused)
}

/// Where it stands once in.
fn hud_rect(c: &Ctx, v: &HudView) -> RectF {
    let z = c.input.zone;
    let sh = c.shell();
    // A focused fullscreen window hides the bar: it goes to the very top.
    let fullscreen = v.top.unwrap_or_else(|| hud_top(c.input.windows));
    let y = if fullscreen { z.y + sh.screen_inset } else { control_rect(z, &sh).y };
    RectF::new((z.x + z.w - sh.screen_inset - W).max(z.x + sh.screen_inset), y, W, H)
}

pub(super) fn hud(c: &mut Ctx, v: &HudView, m: &mut dyn Measure) {
    let shown = v.shown.clamp(0.0, 1.0);
    if shown <= 0.0 {
        return;
    }
    let mut r = hud_rect(c, v);
    r.y -= SLIDE * (1.0 - shown);
    let start = c.prims.len();
    c.glass_pane("hud", r, RADIUS, &c.glass_drops());
    let disc = RectF::new(r.x + PAD, r.y + (H - DISC) / 2.0, DISC, DISC);
    let ink = if v.faint {
        c.plate("hud-disc", disc, c.tile(DISC / 2.0));
        c.text2()
    } else {
        let glow = c.glow((4.0, 12.0, -4.0), c.accent()[1]);
        c.raised("hud-disc", disc, c.gradient(DISC / 2.0, c.accent()), &glow);
        c.on_accent()
    };
    c.icon(RectF::new(disc.x + (DISC - ICON) / 2.0, disc.y + (DISC - ICON) / 2.0, ICON, ICON), v.icon, ink);

    let (x0, x1) = (disc.x + DISC + 12.0, r.x + r.w - PAD - 2.0);
    let label_style = c.ts(13.0, 600, c.text_color());
    let value_style = c.ts(13.0, 600, c.text2());
    let line = 13.0 * 1.3;
    let two = v.level.is_some() || !v.detail.is_empty();
    let ly = if two { r.y + 14.0 } else { r.y + (H - line) / 2.0 };
    let vw = if v.value.is_empty() { 0.0 } else { m.text_width(v.value, &value_style) };
    if vw > 0.0 {
        c.text((x1 - vw, ly), v.value, value_style);
    }
    let room = (x1 - x0 - if vw > 0.0 { vw + 10.0 } else { 0.0 }).max(0.0);
    c.text((x0, ly), m.ellipsize(v.label, room, &label_style), label_style);

    if let Some(level) = v.level {
        let y = r.y + 40.0;
        let w = x1 - x0;
        let track = c.pal().track;
        c.plate("hud-track", RectF::new(x0, y, w, BAR), PlateStyle::fill(BAR / 2.0, track, track));
        let fill = w * level.clamp(0.0, 1.0);
        if fill >= 0.5 {
            let [light, deep] = c.accent();
            let deep = if c.dark() { deep } else { nova_paint::accent::on_tile(deep) };
            let k = if v.faint { FAINT } else { 1.0 };
            let style = PlateStyle { across: true, ..PlateStyle::fill(BAR / 2.0, light.with_alpha(light.a * k), deep.with_alpha(deep.a * k)) };
            c.plate("hud-fill", RectF::new(x0, y, fill.max(BAR), BAR), style);
        }
    } else if !v.detail.is_empty() {
        let style = c.ts(12.0, 500, c.text2());
        c.text((x0, r.y + 34.0), m.ellipsize(v.detail, x1 - x0, &style), style);
    }
    c.shrink_from(start, (r.x + r.w / 2.0, r.y), GROW + (1.0 - GROW) * shown);
    c.fade_from(start, shown);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;

    fn view(level: Option<f32>, shown: f32) -> HudView<'static> {
        HudView { icon: Icon::Volume, label: "HyperX QuadCast", detail: "", value: "65", level, faint: false, shown, top: None }
    }

    #[test]
    fn it_sits_under_the_right_pill_with_its_bar() {
        let t = theme();
        let s = build(&ShellInput { hud: Some(view(Some(0.65), 1.0)), ..input(&t, &[]) }, &mut Mono);
        let hud = plate(&s, "hud").expect("the indicator");
        let cc = control_rect(RectF::new(0.0, 0.0, 1920.0, 1080.0), &t.shell);
        assert_eq!(hud.x + hud.w, cc.x + cc.w, "its right edge on the control centre's");
        assert_eq!(hud.y, cc.y, "under the top bar, as the panel");
        let (track, fill) = (plate(&s, "hud-track").unwrap(), plate(&s, "hud-fill").unwrap());
        assert!((fill.w - track.w * 0.65).abs() < 0.01);
        assert!(texts(&s).contains(&"HyperX QuadCast") && texts(&s).contains(&"65"));
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Opacity(_))), "in: drawn as it is");
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "hud").is_none());
    }

    #[test]
    fn it_comes_down_and_fades_and_the_player_has_two_lines() {
        let t = theme();
        let at = |shown| build(&ShellInput { hud: Some(view(Some(0.2), shown)), ..input(&t, &[]) }, &mut Mono);
        let (half, full) = (at(0.5), at(1.0));
        assert!(plate(&half, "hud").unwrap().y < plate(&full, "hud").unwrap().y, "it comes down into place");
        assert!(half.prims.contains(&Prim::Opacity(0.5)));
        assert!(plate(&at(0.0), "hud").is_none());
        let song = HudView { icon: Icon::Play, label: "Inner Motion", detail: "Tlhompho Matlebyane · Chrome", value: "", level: None, faint: false, shown: 1.0, top: None };
        let s = build(&ShellInput { hud: Some(song), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&s, "hud-track").is_none(), "no bar for a track");
        assert!(texts(&s).contains(&"Tlhompho Matlebyane · Chrome"));
    }
}
