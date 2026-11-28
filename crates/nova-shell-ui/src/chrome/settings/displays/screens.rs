// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The monitors as pictures, as macOS's Displays draws them (the kit's
//! `.mons`): each a miniature of the desktop's wallpaper in a dark bezel,
//! shaped like the mode it runs and as large as its panel beside the
//! others, its number on it, its name and `32″ · HDMI · основной` under
//! it; the one shown ringed in the accent. With several, a click on one
//! shows it.

use super::*;
use nova_paint::WallpaperLook;

/// Geometry after the kit's `.mons`.
mod mon {
    /// Above the pictures, under the labels, and between two monitors.
    pub const TOP: f32 = 22.0;
    pub const BOTTOM: f32 = 16.0;
    pub const GAP: f32 = 28.0;
    /// The widest picture (the largest panel), and the narrowest.
    pub const WIDE: f32 = 150.0;
    pub const NARROW: f32 = 84.0;
    /// Picture to name, the name's line and the facts'.
    pub const LABEL_GAP: f32 = 10.0;
    pub const NAME: f32 = 18.0;
    pub const FACTS: f32 = 16.0;
    pub const RADIUS: f32 = 10.0;
    /// The bezel, the gap in the ring, the ring: `0 0 0 3px`, `5px`, `7px`.
    pub const BEZEL: f32 = 3.0;
    pub const RING_GAP: f32 = 5.0;
    pub const RING: f32 = 7.0;
    /// The number's disc.
    pub const BADGE: f32 = 26.0;
}

/// The kit's bezel: `#1B1D2E`.
const BEZEL: Color = Color::hex(0x1B1D2E);

/// Width and height of each picture, fitting `room` across.
fn sizes(screens: &[Screen], room: f32) -> Vec<(f32, f32)> {
    // As large as each panel when every size is known, else alike.
    let known = screens.iter().all(|s| s.cm.0 > 0);
    let widest = screens.iter().map(|s| s.cm.0).max().unwrap_or(1).max(1) as f32;
    let mut out: Vec<(f32, f32)> = screens
        .iter()
        .map(|s| {
            let w = if known { (mon::WIDE * s.cm.0 as f32 / widest).max(mon::NARROW) } else { mon::WIDE };
            let aspect = if s.pixels.0 > 0 && s.pixels.1 > 0 { s.pixels.1 as f32 / s.pixels.0 as f32 } else { 9.0 / 16.0 };
            (w, w * aspect)
        })
        .collect();
    let total = out.iter().map(|(w, _)| w).sum::<f32>() + mon::GAP * screens.len().saturating_sub(1) as f32;
    let gaps = mon::GAP * screens.len().saturating_sub(1) as f32;
    if total > room && total > gaps {
        let k = ((room - gaps) / (total - gaps)).max(0.0);
        out.iter_mut().for_each(|(w, h)| (*w, *h) = (*w * k, *h * k));
    }
    out
}

/// The pictures in a row of `g`.
pub(super) fn draw(c: &mut Ctx, g: &mut Group, d: &DisplaysModel, m: &mut dyn Measure) {
    let room = g.width() - 2.0 * row::PAD;
    let sizes = sizes(&d.screens, room);
    let tallest = sizes.iter().map(|(_, h)| *h).fold(0.0, f32::max);
    let h = mon::TOP + tallest + mon::LABEL_GAP + mon::NAME + mon::FACTS + mon::BOTTOM;
    let tile = g.custom(c, h, 0.0);
    let across = sizes.iter().map(|(w, _)| w).sum::<f32>() + mon::GAP * sizes.len().saturating_sub(1) as f32;
    let mut x = tile.x + (tile.w - across) / 2.0;
    let theme = c.input.theme;
    let mode = c.input.mode;
    let p = theme.palette(mode).clone();
    let wall = theme.wallpapers.get(d.wallpaper).or(theme.wallpapers.first());
    let several = d.screens.len() > 1;
    for (i, (s, (w, ph))) in d.screens.iter().zip(sizes).enumerate() {
        // Their bottoms line up, as monitors on a desk.
        let bottom = (tile.y + mon::TOP + tallest).round();
        let pic = RectF::new(x.round(), bottom - ph.round(), w.round(), ph.round());
        let column = RectF::new(pic.x - mon::GAP / 2.0, tile.y, pic.w + mon::GAP, tile.h);
        let action: Action = MonitorAction::Monitor(i).into();
        let on = i == d.monitor;
        let mut drops = vec![(0.0, 0.0, mon::BEZEL, BEZEL)];
        if on {
            drops.extend([(0.0, 0.0, mon::RING_GAP, p.ring_gap), (0.0, 0.0, mon::RING, c.accent()[1])]);
        }
        drops.push((10.0, 20.0, -10.0, p.shadow));
        c.shadows(&format!("set-mon-pic-{i}"), pic, mon::RADIUS, &drops);
        match wall {
            Some(wall) => {
                let look = WallpaperLook::of(wall, p.wallpaper_base, mode);
                c.prims.push(Prim::Wallpaper { id: format!("set-mon-wall-{i}"), rect: pic, radius: mon::RADIUS, look });
            }
            None => c.plate(format!("set-mon-wall-{i}"), pic, PlateStyle::fill(mon::RADIUS, p.tile_strong_top, p.tile_strong_bottom)),
        }
        badge(c, i, pic, m);
        let bright = on || (several && c.hovered(column, &action));
        let name = c.ts(13.0, 500, if bright { c.text_color() } else { c.text2() });
        let top = pic.y + pic.h + mon::LABEL_GAP;
        centred(c, column, top, mon::NAME, &s.name, name, m);
        let facts = c.ts(12.0, 400, c.text2());
        centred(c, column, top + mon::NAME, mon::FACTS, &s.facts, facts, m);
        if several {
            c.hits.push(Hit { rect: column, action });
        }
        x += w + mon::GAP;
    }
}

/// The monitor's number on a light disc in the middle of its picture.
fn badge(c: &mut Ctx, i: usize, pic: RectF, m: &mut dyn Measure) {
    let r = RectF::new(pic.x + (pic.w - mon::BADGE) / 2.0, pic.y + (pic.h - mon::BADGE) / 2.0, mon::BADGE, mon::BADGE);
    let disc = Color::WHITE.with_alpha(0.8);
    c.plate(format!("set-mon-num-{i}"), r, PlateStyle::fill(mon::BADGE / 2.0, disc, disc));
    let st = c.ts(13.0, 600, BEZEL);
    let n = (i + 1).to_string();
    let w = m.text_width(&n, &st);
    c.text((r.x + (r.w - w) / 2.0, r.y + (r.h - 13.0 * 1.3) / 2.0), n, st);
}

/// `text` centred in `column`, on a line `line` high from `top`.
fn centred(c: &mut Ctx, column: RectF, top: f32, line: f32, text: &str, st: TextStyle, m: &mut dyn Measure) {
    let shown = m.ellipsize(text, column.w - 4.0, &st);
    let w = m.text_width(&shown, &st);
    c.text((column.x + (column.w - w) / 2.0, top + (line - st.size * 1.3) / 2.0), shown, st);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn two() -> DisplaysModel {
        let mut d = g8(None, Some(true));
        d.monitors = vec!["Odyssey G8".into(), "U28E590".into()];
        d.screens[0].facts = "32″ · HDMI · основной".into();
        d.screens.push(Screen { name: "U28E590".into(), facts: "28″ · DisplayPort".into(), pixels: (3840, 2160), cm: (61, 35) });
        d
    }

    fn pictures(s: &Scene) -> Vec<RectF> {
        s.prims.iter().filter_map(|p| match p { Prim::Wallpaper { id, rect, .. } if id.starts_with("set-mon-wall-") => Some(*rect), _ => None }).collect()
    }

    #[test]
    fn each_monitor_is_a_picture_as_large_as_its_panel() {
        let s = scene_of(model(Some(two())));
        let pics = pictures(&s);
        assert_eq!(pics.len(), 2);
        assert!(pics[0].w > pics[1].w, "the 32″ wider than the 28″");
        assert!((pics[0].h / pics[0].w - 9.0 / 16.0).abs() < 0.02, "shaped like its mode");
        assert_eq!(pics[0].y + pics[0].h, pics[1].y + pics[1].h, "bottoms in line");
        assert!(has_text(&s, "32″ · HDMI · основной") && has_text(&s, "28″ · DisplayPort") && has_text(&s, "U28E590"));
        assert!(actions(&s).contains(&MonitorAction::Monitor(1).into()), "the other one is a click");
    }

    #[test]
    fn the_one_shown_is_ringed() {
        let mut d = two();
        d.monitor = 1;
        let s = scene_of(model(Some(d)));
        let rings = |i: usize| s.prims.iter().filter(|p| matches!(p, Prim::Shadow { id, .. } if Prim::shadow_group(id) == format!("set-mon-pic-{i}"))).count();
        assert!(rings(1) > rings(0), "bezel and shadow for both, the ring for the one shown");
    }

    #[test]
    fn pictures_fit_a_narrow_page_and_unknown_sizes_go_alike() {
        let screens = vec![Screen { pixels: (2560, 1440), ..Default::default() }, Screen { pixels: (1920, 1200), ..Default::default() }];
        let s = sizes(&screens, 1000.0);
        assert_eq!((s[0].0, s[1].0), (mon::WIDE, mon::WIDE), "no sizes: alike");
        assert!((s[1].1 / s[1].0 - 0.625).abs() < 1e-3, "16:10");
        let narrow = sizes(&screens, 200.0);
        assert!(narrow[0].0 + narrow[1].0 + mon::GAP <= 200.5, "they shrink to fit");
    }
}
