// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A slider, the kit's `.sl`: a 6 px track, the accent filling it from the
//! left up to the value, a round 20 px knob over it and, while the pointer
//! holds it, the value in a tip above the knob. Where on the track a
//! pointer lands, as a value.

use crate::{accent, Ground, Measure, PlateStyle, Prim, ShadowStyle, TextStyle};
use nova_anim::RectF;
use nova_theme::Color;

/// The slider's height; the track and the knob are centred in it.
pub const HEIGHT: f32 = 22.0;
const TRACK: f32 = 6.0;
pub const KNOB: f32 = 20.0;
/// The knob on a dark ground: white would glare.
const KNOB_DARK: Color = Color::hex(0xF4F5FF);
/// The knob's shadows: `0 2px 6px`, `0 0 0 .5px`.
const KNOB_SHADOW: Color = Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.3);
const KNOB_EDGE: Color = Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.1);
/// The tip: `4px 9px` around 12 / 600 white text on dark glass, its bottom
/// 4 px above the slider.
const TIP_PAD: (f32, f32) = (9.0, 4.0);
const TIP_GAP: f32 = 4.0;
const TIP_FILL: Color = Color::rgba(40.0 / 255.0, 42.0 / 255.0, 66.0 / 255.0, 0.82);
/// Arrow keys move it by a twentieth of its range.
pub const STEP: f32 = 1.0 / 20.0;

/// A slider as it is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slider<'a> {
    /// Where it stands, 0 to 1.
    pub value: f32,
    /// The accent, light end and deep end: the fill runs from one to the other.
    pub accent: [Color; 2],
    /// The value over the knob, while the pointer holds it.
    pub tip: Option<&'a str>,
    pub disabled: bool,
}

/// Where the knob's centre is on a slider at `rect` standing at `value`.
pub fn knob_x(rect: RectF, value: f32) -> f32 {
    rect.x + rect.w * value.clamp(0.0, 1.0)
}

/// The value under a pointer at `x` on a slider at `rect`: the knob's
/// centre goes where the pointer is, held at the ends.
pub fn value_at(x: f32, rect: RectF) -> f32 {
    if rect.w <= 0.0 { 0.0 } else { ((x - rect.x) / rect.w).clamp(0.0, 1.0) }
}

impl Slider<'_> {
    /// Its prims at `rect` (as wide as the track, [`HEIGHT`] high), bottom
    /// first; `track` and `knob` come from the palette.
    pub fn prims(&self, id: &str, rect: RectF, ground: &Ground, track: Color, knob: Color, m: &mut dyn Measure) -> Vec<Prim> {
        // A dead slider, as a dead button.
        let k = if self.disabled { ground.liquid.disabled } else { 1.0 };
        let fade = |c: Color| c.with_alpha(c.a * k);
        let mut out = Vec::new();
        let ty = rect.y + (HEIGHT - TRACK) / 2.0;
        let r = TRACK / 2.0;
        out.push(Prim::Plate { id: format!("{id}-track"), rect: RectF::new(rect.x, ty, rect.w, TRACK), style: PlateStyle::fill(r, fade(track), fade(track)) });
        let x = knob_x(rect, self.value);
        let [light, deep] = self.accent;
        // On a light tile the deep end darkens as a toggle's groove does, so a light accent still reads.
        let deep = if ground.dark { deep } else { accent::on_tile(deep) };
        if x - rect.x >= 0.5 {
            let fill = PlateStyle { across: true, ..PlateStyle::fill(r, fade(light), fade(deep)) };
            out.push(Prim::Plate { id: format!("{id}-fill"), rect: RectF::new(rect.x, ty, x - rect.x, TRACK), style: fill });
        }
        let kr = RectF::new(x - KNOB / 2.0, rect.y + (HEIGHT - KNOB) / 2.0, KNOB, KNOB);
        let drop = |i: usize, offset_y, blur, spread, color| Prim::Shadow { id: Prim::shadow_id(&format!("{id}-knob"), i), frame: kr, style: ShadowStyle { radius: KNOB / 2.0, offset_y, blur, spread, color: fade(color) } };
        out.push(drop(1, 0.0, 0.0, 0.5, KNOB_EDGE));
        out.push(drop(0, 2.0, 6.0, 0.0, KNOB_SHADOW));
        let fill = fade(if ground.dark { KNOB_DARK } else { knob });
        out.push(Prim::Plate { id: format!("{id}-knob"), rect: kr, style: PlateStyle::fill(KNOB / 2.0, fill, fill) });
        if let Some(text) = self.tip {
            let style = TextStyle { size: 12.0, weight: 600, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
            let (w, h) = (m.text_width(text, &style) + 2.0 * TIP_PAD.0, 14.0 + 2.0 * TIP_PAD.1);
            let tip = RectF::new(x - w / 2.0, rect.y - TIP_GAP - h, w, h);
            out.push(Prim::Plate { id: format!("{id}-tip"), rect: tip, style: PlateStyle::fill(h / 2.0, TIP_FILL, TIP_FILL) });
            out.push(Prim::Text { pos: (tip.x + TIP_PAD.0, tip.y + TIP_PAD.1 + (14.0 - 12.0 * 1.3) / 2.0), text: text.to_owned(), style });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            7.0 * text.chars().count() as f32
        }
    }

    fn ground(dark: bool) -> Ground {
        Ground::designed(dark, Color::WHITE, Color::WHITE, Color::WHITE)
    }

    fn plate(p: &[Prim], name: &str) -> Option<(RectF, PlateStyle)> {
        p.iter().find_map(|p| match p { Prim::Plate { id, rect, style } if id == name => Some((*rect, *style)), _ => None })
    }

    const INDIGO: [Color; 2] = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
    const TRACK_C: Color = Color::rgba(0.12, 0.12, 0.31, 0.1);

    #[test]
    fn the_fill_runs_to_the_knob_s_centre() {
        let rect = RectF::new(100.0, 50.0, 200.0, HEIGHT);
        let p = Slider { value: 0.6, accent: INDIGO, tip: None, disabled: false }.prims("gt", rect, &ground(false), TRACK_C, Color::WHITE, &mut Mono);
        let (track, _) = plate(&p, "gt-track").unwrap();
        assert_eq!((track.y, track.h, track.w), (58.0, 6.0, 200.0), "6 px, centred in 22");
        let (fill, style) = plate(&p, "gt-fill").unwrap();
        assert_eq!(fill.w, 120.0);
        assert!(style.across, "the kit's 90deg gradient");
        assert_eq!((style.top, style.bottom), (INDIGO[0], INDIGO[1]));
        let (knob, _) = plate(&p, "gt-knob").unwrap();
        assert_eq!((knob.x + knob.w / 2.0, knob.y, knob.w), (220.0, 51.0, 20.0));
        assert!(plate(&p, "gt-tip").is_none());
    }

    #[test]
    fn empty_has_no_fill_and_light_accents_darken_on_light() {
        let rect = RectF::new(0.0, 0.0, 100.0, HEIGHT);
        let orange = [Color::hex(0xF9AE78), Color::hex(0xF27F3D)];
        let at = |value: f32, dark: bool| Slider { value, accent: orange, tip: None, disabled: false }.prims("s", rect, &ground(dark), TRACK_C, Color::WHITE, &mut Mono);
        assert!(plate(&at(0.0, false), "s-fill").is_none());
        assert_eq!(plate(&at(1.0, false), "s-fill").unwrap().1.bottom, accent::on_tile(orange[1]));
        assert_eq!(plate(&at(1.0, true), "s-fill").unwrap().1.bottom, orange[1], "a dark ground keeps it");
        assert_eq!(plate(&at(0.5, true), "s-knob").unwrap().1.top, KNOB_DARK);
    }

    #[test]
    fn the_tip_floats_over_the_knob() {
        let rect = RectF::new(0.0, 100.0, 200.0, HEIGHT);
        let p = Slider { value: 0.5, accent: INDIGO, tip: Some("60%"), disabled: false }.prims("s", rect, &ground(false), TRACK_C, Color::WHITE, &mut Mono);
        let (tip, _) = plate(&p, "s-tip").unwrap();
        assert_eq!((tip.x + tip.w / 2.0, tip.y + tip.h), (100.0, 96.0));
        assert_eq!(tip.w, 21.0 + 18.0);
    }

    #[test]
    fn pointers_map_to_values_held_at_the_ends() {
        let rect = RectF::new(100.0, 0.0, 200.0, HEIGHT);
        assert_eq!(value_at(200.0, rect), 0.5);
        assert_eq!((value_at(40.0, rect), value_at(900.0, rect)), (0.0, 1.0));
        assert_eq!(knob_x(rect, value_at(250.0, rect)), 250.0);
    }

    #[test]
    fn a_dead_slider_fades() {
        let rect = RectF::new(0.0, 0.0, 100.0, HEIGHT);
        let p = Slider { value: 0.5, accent: INDIGO, tip: None, disabled: true }.prims("s", rect, &ground(false), TRACK_C, Color::WHITE, &mut Mono);
        assert_eq!(plate(&p, "s-knob").unwrap().1.top.a, 0.45);
    }
}
