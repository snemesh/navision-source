// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Обои: the wallpapers as previews drawn by the desktop's own
//! shader, the drift of their folds and the star dust.

use super::*;
use nova_paint::WallpaperLook;

/// The wallpaper previews, after the kit's `.wth`: in a row of their
/// group, each in a button, the chosen one ringed.
mod wall {
    /// Padding of a button around its preview, and the gap to the label.
    pub const PAD: f32 = 10.0;
    pub const LABEL_GAP: f32 = 8.0;
    pub const RADIUS: f32 = 12.0;
    /// Previews are shaped like the screen, within these width : height.
    pub const ASPECT: (f32, f32) = (1.3, 2.0);
    /// The shortest preview when the window is too low for the screen's
    /// shape: the switches under it still fit.
    pub const MIN_H: f32 = 32.0;
    /// Ring of the chosen one: 2 px of the accent, then 3 px more of it at 20 %.
    pub const RING: (f32, f32, f32) = (2.0, 5.0, 0.2);
    /// Hairline of the others: `0 0 0 .5px edge`.
    pub const HAIR: f32 = 0.5;
}

/// Обои in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Обои"
    }
    fn words(&self) -> &'static str {
        "фон картинка атлас пыль wallpaper background"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Обои", "Атлас или холмы, движение и звёздная пыль")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Image, a.peach)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Движение", "Звёздная пыль"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        WallpaperModel { wallpaper: 0, motion: true, dust: true, ..Default::default() }.into()
    }
}

impl PageAction for WallpaperAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        let WallpaperAction::Pick(i) = self;
        fixed(Role::Radio, format!("Обои {}", i + 1))
    }
}

impl From<WallpaperModel> for SettingsView<'_> {
    fn from(v: WallpaperModel) -> Self {
        SettingsView::new(section::WALLPAPER, v)
    }
}

impl Body for WallpaperModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

fn section(c: &mut Ctx, v: &WallpaperModel, area: RectF, m: &mut dyn Measure) {
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    // The previews give way first when the window is low: the switches
    // under them stay inside it.
    let room = bottom - area.y - row::GROUP_GAP - 2.0 * row::H_SUB;
    let mut g = Group::new(c, "settings-walls", mx, area.y, mw);
    wallpapers(c, v, &mut g, room, m);
    let y = g.end(c) + row::GROUP_GAP;
    let mut g = Group::new(c, "set-wall-group", mx, y, mw);
    for (k, (key, t, sub, on)) in [(SettingKey::Motion, "Движение", "Ткань атласа медленно плывёт, свет смещается", v.motion), (SettingKey::Dust, "Звёздная пыль", "Мерцание поверх обоев", v.dust)].into_iter().enumerate() {
        g.row(c, Row::new(&format!("set-wall-{k}"), t, sub, Trail::Switch(on, Action::Toggle(key))), m);
    }
    g.end(c);
}

/// The wallpapers, each a miniature of itself drawn by the desktop's
/// shader, in a row of `g` at most `room` high.
fn wallpapers(c: &mut Ctx, v: &WallpaperModel, g: &mut Group, room: f32, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let mode = c.input.mode;
    let p = theme.palette(mode);
    let n = theme.wallpapers.len().max(1) as f32;
    let bw = (g.width() - 20.0 - (n - 1.0) * set::GAP) / n;
    let pw = bw - 2.0 * wall::PAD;
    let (ow, oh) = if v.screen.0 > 0.0 && v.screen.1 > 0.0 { v.screen } else { c.input.output };
    let shaped = (pw / (ow / oh.max(1.0)).clamp(wall::ASPECT.0, wall::ASPECT.1)).round();
    let chrome = 20.0 + 2.0 * wall::PAD + wall::LABEL_GAP + set::CHOICE_LABEL_H;
    let ph = shaped.min(room - chrome).max(wall::MIN_H);
    let tile = g.custom(c, ph + chrome, 0.0);
    let accent = c.accent()[1];
    for (i, w) in theme.wallpapers.iter().enumerate() {
        let b = RectF::new(tile.x + 10.0 + i as f32 * (bw + set::GAP), tile.y + 10.0, bw, tile.h - 20.0);
        let on = v.wallpaper == i;
        let pv = RectF::new(b.x + wall::PAD, b.y + wall::PAD, pw, ph);
        let (ring, outer, alpha) = wall::RING;
        let drops = if on { vec![(0.0, 0.0, ring, accent), (0.0, 0.0, outer, accent.with_alpha(alpha))] } else { vec![(0.0, 0.0, wall::HAIR, p.edge)] };
        c.shadows(&format!("settings-wall-pv-{i}"), pv, wall::RADIUS, &drops);
        let look = WallpaperLook::of(w, p.wallpaper_base, mode);
        c.prims.push(Prim::Wallpaper { id: format!("settings-wall-img-{i}"), rect: pv, radius: wall::RADIUS, look });
        let action: Action = WallpaperAction::Pick(i).into();
        c.choice_label(b, pv.y + ph + wall::LABEL_GAP, &w.name, on || c.hovered(b, &action), m);
        c.hits.push(Hit { rect: b, action });
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn scene(t: &Theme, mode: Mode, wallpaper: usize, output: (f32, f32)) -> Scene {
        let mut inp = input(t, &[]);
        inp.mode = mode;
        inp.output = output;
        inp.zone = RectF::new(0.0, 0.0, output.0, output.1);
        let v: SettingsView = WallpaperModel { wallpaper, motion: true, dust: true, ..Default::default() }.into();
        inp.settings = Some(&v);
        build(&inp, &mut Mono)
    }

    fn previews(s: &Scene) -> Vec<(RectF, WallpaperLook)> {
        s.prims.iter().filter_map(|p| match p { Prim::Wallpaper { rect, look, .. } => Some((*rect, *look)), _ => None }).collect()
    }

    fn drops(s: &Scene, i: usize) -> Vec<(f32, Color)> {
        let id = format!("settings-wall-pv-{i}");
        s.prims.iter().filter_map(|p| match p { Prim::Shadow { id: d, style, .. } if Prim::shadow_group(d) == id => Some((style.spread, style.color)), _ => None }).collect()
    }

    #[test]
    fn every_wallpaper_has_a_preview_in_its_own_colors_and_mode() {
        let t = theme();
        for mode in [Mode::Light, Mode::Dark] {
            let s = scene(&t, mode, 0, (1920.0, 1080.0));
            let pv = previews(&s);
            assert_eq!(pv.len(), t.wallpapers.len());
            for ((_, look), w) in pv.iter().zip(&t.wallpapers) {
                assert_eq!(look.colors.to_vec(), w.colors(mode), "{}", w.id);
                assert_eq!(look.style, w.style, "{}: drawn in its own style", w.id);
                assert_eq!((look.base, look.dark), (t.palette(mode).wallpaper_base, mode == Mode::Dark));
            }
            for (i, w) in t.wallpapers.iter().enumerate() {
                let hit = s.hits.iter().find(|h| h.action == WallpaperAction::Pick(i).into()).expect("a button per wallpaper").rect;
                assert!(s.prims.iter().any(|p| matches!(p, Prim::Text { text, pos, .. } if *text == w.name && pos.1 > hit.y && pos.1 < hit.y + hit.h)), "{} under its preview", w.name);
            }
        }
    }

    #[test]
    fn previews_are_shaped_like_the_screen_in_one_row() {
        let t = theme();
        let s = scene(&t, Mode::Light, 0, (1920.0, 1080.0));
        let pv = previews(&s);
        let r = pv[0].0;
        assert!((r.w / r.h - 16.0 / 9.0).abs() < 0.03, "{r:?}");
        assert!(pv.iter().all(|(p, _)| p.y == r.y && p.h == r.h), "one row");
        assert!(pv.windows(2).all(|w| (w[1].0.x - (w[0].0.x + w[0].0.w) - (set::GAP + 2.0 * wall::PAD)).abs() < 1e-3), "even gaps");
        // The group spans the content, as the switches under it do.
        let tile = plate(&s, "settings-walls").unwrap();
        let switches = plate(&s, "set-wall-group").unwrap();
        assert_eq!(tile.x + tile.w, switches.x + switches.w);
        // A low window keeps the switches inside it.
        let low = scene(&t, Mode::Light, 0, (1440.0, 900.0));
        let switches = plate(&low, "set-wall-group").unwrap();
        assert!(switches.y + switches.h <= super::super::tests::floor(&low), "{switches:?}");
        assert!(previews(&low)[0].0.h >= wall::MIN_H);
    }

    #[test]
    fn the_chosen_one_is_ringed_in_the_accent() {
        let t = theme();
        let s = scene(&t, Mode::Dark, 2, (1920.0, 1080.0));
        let acc = t.accent.chosen[1];
        let mut ring = drops(&s, 2);
        ring.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(ring, [(2.0, acc), (5.0, acc.with_alpha(0.2))]);
        assert_eq!(drops(&s, 0), [(0.5, t.dark.edge)], "the others: a hairline");
        let label = |name: &str| s.prims.iter().find_map(|p| match p { Prim::Text { text, style, .. } if text == name => Some(style.color), _ => None }).unwrap();
        assert_eq!((label("Сумерки"), label("Рассвет")), (t.dark.text, t.dark.text_secondary));
    }

    #[test]
    fn a_pointed_at_choice_brightens_its_name() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let v = super::super::tests::view(section::WALLPAPER);
        inp.settings = Some(&v);
        let s = build(&inp, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == WallpaperAction::Pick(1).into()).unwrap().clone();
        assert!(highlights(&hit.action));
        inp.hover = Some(&hit);
        let s = build(&inp, &mut Mono);
        let color = s.prims.iter().find_map(|p| match p { Prim::Text { text, style, .. } if text == "Аврора" => Some(style.color), _ => None }).unwrap();
        assert_eq!(color, t.light.text);
    }
}
