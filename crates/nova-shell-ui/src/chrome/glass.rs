// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Toggles and segments in the chrome: a thin-glass groove pressed into the
//! tile with a bead running in it, or with a Liquid Glass plate under the
//! chosen label, which slides to the next choice ([`nova_paint::Slides`]:
//! the scene says where it lies, the input where it is on its way). The
//! materials are `nova_paint`'s, shared with the apps.

use super::{Ctx, Measure};
use nova_anim::RectF;
use nova_paint::{accent::label_on, button::Size};
use nova_paint::{Glass, Icon, SlideAt, Thin, Tint, Toggle, GROOVE_INSET};
use nova_theme::Color;

/// The light line along the top of a matte tile.
pub(super) const TILE_RIM: f32 = 1.25;
/// Toggle track, and the gap between it and the bead.
pub(super) const SWITCH_W: f32 = nova_paint::toggle::SIZE.0;
pub(super) const SWITCH_H: f32 = nova_paint::toggle::SIZE.1;
/// A hovered segment shows its plate this much, where it would move.
const SEG_GHOST: f32 = 0.38;

impl Ctx<'_, '_> {
    /// The plate lying in a segment groove: Liquid Glass like the buttons,
    /// denser so the choice reads at a glance; `ghost` shows it faint (hover).
    /// `on_dark`: on a dark ground whatever the theme (a terminal's title bar).
    pub(super) fn segment_plate(&self, h: f32, tint: Tint, ghost: bool, on_dark: bool) -> Glass {
        let g = Glass::in_groove(h, tint, &self.ground(on_dark));
        if ghost { g.faded(SEG_GHOST) } else { g }
    }

    /// A toggle with its top-left at (`x`, `y`): a glass bead in a groove;
    /// on, the groove fills with the accent and the bead sits right.
    /// The control is `nova_paint`'s, shared with the apps.
    pub(super) fn toggle(&mut self, id: &str, x: f32, y: f32, on: bool, accent: [Color; 2]) {
        let ground = self.ground(false);
        self.prims.extend(Toggle::new(on).prims(id, x, y, accent, self.input.theme.chrome.knob, &ground));
    }

    /// The width [`Self::segments`] takes for `items` when it has room.
    pub(super) fn segments_width(&self, items: &[(&str, bool)], m: &mut dyn Measure) -> f32 {
        let h = Size::M.height();
        let pad = (h - 2.0 * GROOVE_INSET) / 2.0;
        let (fs, fw) = Size::M.text();
        let style = self.ts(fs, fw, Color::WHITE);
        2.0 * GROOVE_INSET + items.iter().map(|(label, _)| m.text_width(label, &style) + 2.0 * pad).sum::<f32>()
    }

    /// Segments sized by their labels, from `x` at most `max_w` wide and
    /// centred on `cy`: a groove with a plate of size M under each selected
    /// label, padding half the plate's height. `checks` puts a tick slot
    /// before every label (several can be on); otherwise exactly one is,
    /// and its plate is drawn where it is on its way to it, if it is.
    /// A hovered unselected segment shows a ghost of the plate. Returns the
    /// hit rect of each segment.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub(super) fn segments(&mut self, id: &str, x: f32, cy: f32, max_w: f32, items: &[(&str, bool)], tint: Tint, checks: bool, hovered: &dyn Fn(RectF, usize) -> bool, m: &mut dyn Measure) -> Vec<RectF> {
        const TICK: f32 = 14.0;
        const TICK_GAP: f32 = 6.0;
        let h = Size::M.height();
        let ph = h - 2.0 * GROOVE_INSET;
        let (fs, fw) = Size::M.text();
        let style = self.ts(fs, fw, Color::WHITE);
        let slot = if checks { TICK + TICK_GAP } else { 0.0 };
        let widths: Vec<f32> = items.iter().map(|(label, _)| m.text_width(label, &style) + slot).collect();
        // Padding is half the plate's height; only a row too narrow for that
        // squeezes it, evenly, so the groove never runs past `max_w`.
        let room = max_w - 2.0 * GROOVE_INSET - widths.iter().sum::<f32>();
        let pad = (ph / 2.0).min(room / (2.0 * items.len().max(1) as f32)).max(0.0);
        let total = 2.0 * GROOVE_INSET + widths.iter().map(|w| w + 2.0 * pad).sum::<f32>();
        let y = cy - h / 2.0;
        let groove = Thin::groove(h, None, &self.ground(false));
        self.prims.extend(groove.prims(&format!("{id}-track"), RectF::new(x, y, total, h)));
        let mut bx = x + GROOVE_INSET;
        let hits: Vec<RectF> = widths
            .iter()
            .map(|w| {
                let b = RectF::new(bx, y + GROOVE_INSET, w + 2.0 * pad, ph);
                bx += w + 2.0 * pad;
                b
            })
            .collect();
        // One choice: its plate, under all the labels, where it is on its way.
        let chosen = (!checks).then(|| items.iter().position(|(_, on)| *on)).flatten();
        if let Some(c) = chosen {
            self.slides.push((id.to_owned(), c));
            let at = self.input.slides.iter().find(|(k, _)| k == id).map(|(_, at)| *at);
            self.chosen_plate(id, c, at, &hits, tint, false);
        }
        for (i, ((label, on), b)) in items.iter().zip(&hits).enumerate() {
            let b = *b;
            if (*on && chosen.is_none()) || (!*on && hovered(b, i)) {
                let plate = self.segment_plate(ph, tint, !*on, false);
                self.lay(format!("{id}-{i}"), b, &plate);
            }
            let color = match (on, tint) {
                (true, Tint::Accent(c)) => label_on(c, &self.ground(false)),
                (true, Tint::Clear) => self.text_color(),
                (false, _) => self.text2(),
            };
            let mut tx = b.x + pad;
            if checks {
                let tick = if *on { self.tick() } else { self.text2().with_alpha(0.35) };
                self.icon(RectF::new(tx, b.y + (ph - TICK) / 2.0, TICK, TICK), Icon::Check, tick);
                tx += TICK + TICK_GAP;
            }
            // Same weight on and off, so a label never changes width; up 0.5 px like buttons.
            self.text((tx, b.y + (ph - fs * 1.3) / 2.0 - 0.5), *label, self.ts(fs, fw, color));
        }
        hits
    }

    /// The plate of the chosen segment `c` of segments at `rects`: over it,
    /// or where `at` has it on its way there, with less motion with the one
    /// it dissolves from. `on_dark` as for [`Self::segment_plate`].
    pub(super) fn chosen_plate(&mut self, id: &str, c: usize, at: Option<SlideAt>, rects: &[RectF], tint: Tint, on_dark: bool) {
        let ph = rects[c].h;
        let Some(at) = at else {
            let plate = self.segment_plate(ph, tint, false, on_dark);
            // A viewer that slides the plate itself: its glass here puts the hint.
            if nova_paint::hint::accepted(nova_paint::hint::HintKind::Segment) {
                nova_paint::hint::await_segment(rects[c], rects, c as u16);
            }
            return self.lay(format!("{id}-{c}"), rects[c], &plate);
        };
        if let Some((from, alpha)) = at.from_plate(rects) {
            self.lay(format!("{id}-from"), from, &self.segment_plate(ph, tint, false, on_dark).faded(alpha));
        }
        let (rect, alpha) = at.plate(rects);
        let plate = self.segment_plate(ph, tint, false, on_dark);
        self.lay(format!("{id}-{c}"), rect, &if alpha < 1.0 { plate.faded(alpha) } else { plate });
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{input, theme, Mono};
    use super::super::{Prim, ShellInput};
    use super::*;

    /// The segments «Один», «Два», «Три» with `on` chosen, drawn with `slides`.
    fn draw(on: &[bool], slides: &[(String, SlideAt)]) -> (Vec<Prim>, Vec<(String, usize)>, Vec<RectF>) {
        let t = theme();
        let inp = ShellInput { slides, ..input(&t, &[]) };
        let mut c = Ctx::new(&inp);
        let items = [("Один", on[0]), ("Два", on[1]), ("Три", on[2])];
        let hits = c.segments("seg", 100.0, 200.0, 600.0, &items, Tint::Clear, false, &|_, _| false, &mut Mono);
        (c.prims, c.slides, hits)
    }

    /// The plates drawn, bottom to top, with how opaque their fill is.
    fn plates(prims: &[Prim]) -> Vec<(RectF, f32)> {
        prims.iter().filter_map(|p| match p {
            Prim::Plate { id, rect, style } if id.starts_with("seg-") && id != "seg-track" => Some((*rect, style.top.a)),
            _ => None,
        }).collect()
    }

    fn at(at: f32, speed: f32) -> Vec<(String, SlideAt)> {
        vec![("seg".to_owned(), SlideAt { at, speed, alpha: 1.0, from: None })]
    }

    #[test]
    fn the_scene_says_which_segment_is_chosen() {
        let (prims, slides, hits) = draw(&[false, true, false], &[]);
        assert_eq!(slides, [("seg".to_owned(), 1)]);
        assert_eq!(plates(&prims).iter().map(|p| p.0).collect::<Vec<_>>(), [hits[1]], "at rest it lies over its choice");
        let label = prims.iter().position(|p| matches!(p, Prim::Text { .. })).unwrap();
        let plate = prims.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "seg-1")).unwrap();
        assert!(plate < label, "under every label");
    }

    #[test]
    fn the_frame_that_shows_a_new_choice_keeps_the_plate_where_it_was() {
        let (_, _, hits) = draw(&[true, false, false], &[]);
        let (prims, slides, _) = draw(&[false, false, true], &at(0.0, 0.0));
        assert_eq!(slides, [("seg".to_owned(), 2)], "the new choice, to slide to");
        assert_eq!(plates(&prims).iter().map(|p| p.0).collect::<Vec<_>>(), [hits[0]]);
    }

    #[test]
    fn a_plate_on_its_way_is_drawn_between_stretched_and_paler() {
        let (rest, _, hits) = draw(&[false, false, true], &[]);
        let (prims, _, _) = draw(&[false, false, true], &at(1.5, 20.0));
        let (r, a) = plates(&prims)[0];
        let middle = r.x + r.w / 2.0;
        assert!(middle > hits[1].x + hits[1].w / 2.0 && middle < hits[2].x + hits[2].w / 2.0, "{r:?}");
        assert!(r.w > (hits[1].w + hits[2].w) / 2.0, "stretched: {r:?}");
        assert!(a < plates(&rest)[0].1, "paler");
    }

    #[test]
    fn with_less_motion_both_plates_are_drawn_as_one_dissolves_into_the_other() {
        let (_, _, hits) = draw(&[true, false, false], &[]);
        let look = vec![("seg".to_owned(), SlideAt { at: 2.0, speed: 0.0, alpha: 0.4, from: Some((0, 0.6)) })];
        let (prims, _, _) = draw(&[false, false, true], &look);
        assert_eq!(plates(&prims).iter().map(|p| p.0).collect::<Vec<_>>(), [hits[0], hits[2]]);
    }

    #[test]
    fn several_choices_do_not_slide() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = Ctx::new(&inp);
        let hits = c.segments("days", 0.0, 50.0, 600.0, &[("Пн", true), ("Вт", true)], Tint::Clear, true, &|_, _| false, &mut Mono);
        assert!(c.slides.is_empty());
        let under: Vec<RectF> = c.prims.iter().filter_map(|p| match p { Prim::Plate { id, rect, .. } if id.starts_with("days-") && id != "days-track" => Some(*rect), _ => None }).collect();
        assert_eq!(under, hits, "a plate under each, where it is");
    }
}
