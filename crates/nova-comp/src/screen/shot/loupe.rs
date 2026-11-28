// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The loupe of the area picker: its pixels. When an area is to be picked
//! on an output, its picture is read once into memory (the overlay is never
//! in a capture) and kept only while the picker is open; each frame the
//! loupe shows magnifies the few pixels under the crosshair from it, on the
//! main thread (a few hundred pixels, re-made only when the pointer reaches
//! another pixel). Nothing runs while the pointer rests.

use crate::frame::clock::Redraw;
use super::*;
use crate::render::NovaElement;
use nova_shell_ui::{LoupeView, LOUPE, LOUPE_CELLS, LOUPE_RADIUS};
use smithay::backend::renderer::{
    element::{memory::MemoryRenderBufferRenderElement, Kind},
    gles::GlesRenderer,
};
use std::collections::HashSet;

/// An output's pixels as the picker found them.
struct Frozen {
    size: (u32, u32),
    rgba: Vec<u8>,
}

/// The loupe's magnified picture as last made: on this output, around
/// this pixel, this many physical pixels across.
type Made = ((OutputId, (i32, i32), u32), MemoryRenderBuffer);

#[derive(Default)]
pub struct Loupe {
    frozen: HashMap<OutputId, Frozen>,
    /// Outputs whose pixels are on their way.
    asked: HashSet<OutputId>,
    /// Bumped as a picker opens or closes: pixels for another are dropped.
    generation: u64,
    made: RefCell<Option<Made>>,
}

impl NovaState {
    /// Forget the pixels: the picker opens anew or is gone.
    pub(super) fn shot_loupe_reset(&mut self) {
        let l = &mut self.shot.loupe;
        l.frozen.clear();
        l.asked.clear();
        l.generation += 1;
        *l.made.borrow_mut() = None;
    }

    /// The picker picks an area: the output under the pointer gets its
    /// pixels read, once.
    pub(super) fn shot_loupe_want(&mut self) {
        if !self.shot.picker.as_ref().is_some_and(|p| p.mode == ShotMode::Area) {
            return;
        }
        let pos = self.input.pointer_pos();
        let Some(output) = self.wm.desktop().output_at(pos.x, pos.y) else { return };
        let l = &mut self.shot.loupe;
        if l.frozen.contains_key(&output) || !l.asked.insert(output) {
            return;
        }
        let generation = l.generation;
        self.capture(capture::Request {
            source: Source::Output { output, region: None },
            cursor: false,
            pointer: None,
            wait_damage: false,
            session: None,
            size: None,
            target: capture::Target::Memory,
            owner: None,
            done: Box::new(move |state: &mut NovaState, result| {
                let l = &mut state.shot.loupe;
                if l.generation != generation {
                    return;
                }
                l.asked.remove(&output);
                match result {
                    Ok(Captured { size, pixels: Some(rgba), .. }) => {
                        l.frozen.insert(output, Frozen { size: (size.w.max(0) as u32, size.h.max(0) as u32), rgba });
                        state.frame.redraw(Redraw::Shot);
                    }
                    _ => tracing::debug!(?output, "screenshot loupe: no pixels"),
                }
            }),
        });
    }

    /// What the loupe shows on `output`: the pointer is there, picking an
    /// area (its crosshair, or a selection being dragged), and the pixels
    /// are in.
    pub(super) fn shot_loupe_view(&self, output: OutputId) -> Option<LoupeView> {
        let p = self.shot.picker.as_ref().filter(|p| p.mode == ShotMode::Area)?;
        let pos = self.input.pointer_pos();
        // ⇧⊞4 shows it from the start; the panel, whose selection stays
        // while the pointer goes to its buttons, only while dragging.
        let wanted = p.drag.is_some() || (p.kind == ShotKind::Quick && self.shot_crosshair());
        if self.wm.desktop().output_at(pos.x, pos.y) != Some(output) || !wanted {
            return None;
        }
        let frozen = self.shot.loupe.frozen.get(&output)?;
        let s = self.wm.screen(output);
        let at = ((pos.x - s.x as f64) as f32, (pos.y - s.y as f64) as f32);
        let px = self.shot_loupe_pixel(output, at);
        let color = pixel(frozen, px).unwrap_or([0, 0, 0]);
        let size = match p.drag {
            Some(Drag::New { started: true, .. } | Drag::Handle { .. }) => p.area.map(|(_, r)| {
                let k = self.wm.output_scale(output);
                ((r.w as f64 * k).round() as i32, (r.h as f64 * k).round() as i32)
            }),
            _ => None,
        };
        Some(LoupeView { at, px, color, size })
    }

    /// The physical pixel of `output` at its logical point `at`.
    fn shot_loupe_pixel(&self, output: OutputId, at: (f32, f32)) -> (i32, i32) {
        let k = self.wm.output_scale(output);
        ((at.0 as f64 * k).floor() as i32, (at.1 as f64 * k).floor() as i32)
    }

    /// The magnified pixels in `rect` (the output's logical px), made
    /// again only when the pointer reaches another pixel.
    pub fn shot_loupe_element(&self, renderer: &mut GlesRenderer, output: OutputId, rect: RectF, scale: f64) -> Option<NovaElement> {
        let frozen = self.shot.loupe.frozen.get(&output)?;
        let s = self.wm.screen(output);
        let pos = self.input.pointer_pos();
        let center = self.shot_loupe_pixel(output, ((pos.x - s.x as f64) as f32, (pos.y - s.y as f64) as f32));
        let side = (LOUPE as f64 * scale).round().max(1.0) as u32;
        let key = (output, center, side);
        let mut made = self.shot.loupe.made.borrow_mut();
        if made.as_ref().is_none_or(|(k, _)| *k != key) {
            let px = magnify(&frozen.rgba, frozen.size, center, LOUPE_CELLS, side, LOUPE_RADIUS * scale as f32);
            *made = Some((key, MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (side as i32, side as i32), 1, Transform::Normal, None)));
        }
        let (_, buffer) = made.as_ref()?;
        let at = Point::<f64, Logical>::from((rect.x as f64, rect.y as f64)).to_physical(scale);
        let size: smithay::utils::Size<i32, Logical> = (rect.w.round() as i32, rect.h.round() as i32).into();
        let src = nova_render::full_src((side as i32, side as i32));
        MemoryRenderBufferRenderElement::from_buffer(renderer, at, buffer, None, Some(src), Some(size), Kind::Unspecified).ok().map(Into::into)
    }
}

/// The colour of pixel `p` of `f`, if it is on it.
fn pixel(f: &Frozen, (x, y): (i32, i32)) -> Option<[u8; 3]> {
    let (w, h) = (f.size.0 as i32, f.size.1 as i32);
    if x < 0 || y < 0 || x >= w || y >= h {
        return None;
    }
    let i = ((y * w + x) * 4) as usize;
    f.rgba.get(i..i + 3).map(|c| [c[0], c[1], c[2]])
}

/// `cells` × `cells` pixels of a `size` picture around `center`, each a
/// square of a `side` × `side` picture (RGBA), on a faint grid; past the
/// picture's edge, a dark grey; corners rounded by `radius` (transparent
/// outside).
fn magnify(rgba: &[u8], size: (u32, u32), center: (i32, i32), cells: u32, side: u32, radius: f32) -> Vec<u8> {
    let half = (cells / 2) as i32;
    let (w, h) = (size.0 as i32, size.1 as i32);
    let mut out = vec![0u8; (side * side * 4) as usize];
    let cell = |i: u32| (i * cells / side) as i32;
    for oy in 0..side {
        let cy = cell(oy);
        let sy = center.1 - half + cy;
        let grid_y = oy > 0 && cell(oy - 1) != cy;
        for ox in 0..side {
            let cx = cell(ox);
            let sx = center.0 - half + cx;
            let grid = grid_y || (ox > 0 && cell(ox - 1) != cx);
            let mut c = if sx >= 0 && sy >= 0 && sx < w && sy < h {
                let i = ((sy * w + sx) * 4) as usize;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            } else {
                [40, 40, 44]
            };
            if grid {
                // A line a little off the pixel's own colour: seen on light and dark.
                let toward = if c.iter().map(|&v| v as u32).sum::<u32>() > 382 { 0.0 } else { 255.0 };
                c = c.map(|v| (v as f32 + (toward - v as f32) * 0.16).round() as u8);
            }
            let a = corner_alpha(ox as f32 + 0.5, oy as f32 + 0.5, side as f32, radius);
            let o = ((oy * side + ox) * 4) as usize;
            // Premultiplied, as the renderer takes it.
            out[o..o + 4].copy_from_slice(&[(c[0] as f32 * a) as u8, (c[1] as f32 * a) as u8, (c[2] as f32 * a) as u8, (255.0 * a) as u8]);
        }
    }
    out
}

/// How much of the point (`x`, `y`) of a square `side` with corners rounded
/// by `r` is inside it, smoothed over a pixel.
fn corner_alpha(x: f32, y: f32, side: f32, r: f32) -> f32 {
    let dx = (r - x).max(x - (side - r)).max(0.0);
    let dy = (r - y).max(y - (side - r)).max(0.0);
    if dx == 0.0 || dy == 0.0 {
        return 1.0;
    }
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pixel_under_the_crosshair_fills_the_middle_cell() {
        // 20×20 white with one red pixel at (10, 7).
        let mut rgba = [255u8, 255, 255, 255].repeat(400);
        rgba[(7 * 20 + 10) * 4..][..4].copy_from_slice(&[255, 0, 0, 255]);
        let side = 150;
        let px = magnify(&rgba, (20, 20), (10, 7), 15, side, 0.0);
        let at = |x: u32, y: u32| px[((y * side + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(75, 75), vec![255, 0, 0, 255], "the middle cell is the red pixel");
        assert_eq!(at(75 + 12, 75), vec![255, 255, 255, 255], "its neighbour is white");
        assert_ne!(at(70, 75), vec![255, 0, 0, 255], "a grid line at the cell's edge");
        // Past the picture's edge: dark grey.
        let edge = magnify(&rgba, (20, 20), (0, 0), 15, side, 0.0);
        assert_eq!(edge[..4].to_vec(), vec![40, 40, 44, 255]);
        assert_eq!(pixel(&Frozen { size: (20, 20), rgba }, (10, 7)), Some([255, 0, 0]));
    }

    #[test]
    fn its_corners_are_round() {
        assert_eq!(corner_alpha(0.5, 0.5, 100.0, 14.0), 0.0);
        assert_eq!(corner_alpha(50.0, 0.5, 100.0, 14.0), 1.0, "along an edge");
        assert_eq!(corner_alpha(14.0, 14.0, 100.0, 14.0), 1.0);
        let a = magnify(&[255; 4], (1, 1), (0, 0), 15, 60, 10.0);
        assert_eq!(a[3], 0, "the corner pixel is transparent");
    }
}
