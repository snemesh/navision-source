// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `NOVA_SCENE=compare`: every frame drawn over the flat layer
//! ([`crate::render::compose::Layered`]) is drawn again as built and compared
//! with it channel for channel. The stage of the layer tree is taken only
//! with frames the same as the build's to the byte
//! (`docs/FRAME-ARCHITECTURE-RESEARCH.md` §6, risk R4): `BENCH layers`
//! proves it for a still scene, this for every frame of every transition
//! a check drives — focus, a window opening, the desk sliding — with the
//! layer's damage as it goes. Two references, each a buffer of its own:
//! - `built`: the elements as built, drawn by a damage tracker of their
//!   own frame after frame, as the old adapter (`Built`, gone since
//!   `docs/FRAME-PACING.md` 6l) drew them — the A/B of the layer with the
//!   same damage history;
//! - `whole`: the elements as built, drawn whole each frame — what drawing
//!   by damage alone changes, the floor both are judged against.
//!
//! Three readbacks of the output a frame: a check's own headless NovaOS,
//! never a desk.

use crate::render::NovaElement;
use nova_core::OutputId;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::Element,
            gles::{GlesRenderbuffer, GlesRenderer},
            Bind, ExportMem, Offscreen,
        },
    },
    utils::{Physical, Point, Rectangle, Scale, Size, Transform},
};
use std::{cell::RefCell, collections::HashMap};

/// How often a summary of the frames compared is logged: every 600th, ten
/// seconds of a 60 Hz run — a check reads the last one, and a differing
/// frame is logged on its own anyway.
const SUMMARY_EVERY: u64 = 600;

/// Whether this run compares its frames: read once.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| matches!(std::env::var("NOVA_SCENE").as_deref(), Ok("compare")))
}

/// One reference of an output's frames, and how many differed from it.
struct Pass {
    name: &'static str,
    buffer: GlesRenderbuffer,
    /// Its own damage tracker frame after frame; `None`: drawn whole.
    tracker: Option<OutputDamageTracker>,
    compared: u64,
    differ: u64,
}

impl Pass {
    fn new(renderer: &mut GlesRenderer, name: &'static str, size: Size<i32, Physical>, (scale, turn): (f64, Transform), tracked: bool) -> anyhow::Result<Self> {
        let buffer = renderer.create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())?;
        let tracker = tracked.then(|| OutputDamageTracker::new(size, scale, turn));
        Ok(Self { name, buffer, tracker, compared: 0, differ: 0 })
    }

    /// `elements` drawn into the reference, read back.
    fn draw(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size<i32, Physical>,
        (scale, turn): (f64, Transform),
        elements: &[NovaElement],
        clear: [f32; 4],
    ) -> anyhow::Result<Vec<u8>> {
        let age = usize::from(self.compared > 0 && self.tracker.is_some());
        let mut fb = renderer.bind(&mut self.buffer)?;
        let mut fresh;
        let tracker = match self.tracker.as_mut() {
            Some(t) => t,
            None => {
                fresh = OutputDamageTracker::new(size, scale, turn);
                &mut fresh
            }
        };
        tracker.render_output(renderer, &mut fb, age, elements, clear).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size((size.w, size.h).into()), Fourcc::Abgr8888)?;
        Ok(renderer.map_texture(&mapping)?.to_vec())
    }
}

/// An output's two references.
struct Reference {
    size: Size<i32, Physical>,
    /// The scale its tracker was made with: a monitor's scale changes
    /// with its size kept, and a reference kept by its size drew the
    /// elements where the old scale put them (#1651).
    scale: f64,
    /// Which way the monitor is turned: its pixels are the panel's.
    turn: Transform,
    passes: [Pass; 2],
}

thread_local! {
    static REFERENCES: RefCell<HashMap<OutputId, Reference>> = RefCell::new(HashMap::new());
}

/// `drawn`, the pixels of the frame of `output` as shown (RGBA, rows top
/// to bottom), against `elements` (first = topmost) drawn as built over
/// `clear`, by damage and whole: logged where they differ. `size`: the
/// panel's pixels, the monitor turned by `turn`.
pub fn check(
    renderer: &mut GlesRenderer,
    output: OutputId,
    size: Size<i32, Physical>,
    (scale, turn): (f64, Transform),
    elements: &[NovaElement],
    clear: [f32; 4],
    drawn: &[u8],
) {
    let look = (scale, turn);
    REFERENCES.with(|r| {
        let mut all = r.borrow_mut();
        if all.get(&output).is_none_or(|r| r.size != size || r.scale != scale || r.turn != turn) {
            let made = Pass::new(renderer, "built", size, look, true).and_then(|b| Ok([b, Pass::new(renderer, "whole", size, look, false)?]));
            match made {
                Ok(passes) => all.insert(output, Reference { size, scale, turn, passes }),
                Err(err) => return tracing::error!(%err, "NOVA_SCENE=compare: no buffers for the frames as built"),
            };
        }
        let reference = all.get_mut(&output).expect("made above");
        for pass in &mut reference.passes {
            let pixels = match pass.draw(renderer, size, look, elements, clear) {
                Ok(p) => p,
                Err(err) => return tracing::error!(%err, pass = pass.name, "NOVA_SCENE=compare: the frame as built failed"),
            };
            pass.compared += 1;
            let (n, most) = differ(&pixels, drawn);
            if n > 0 {
                pass.differ += 1;
                let (x0, y0, x1, y1) = spread(&pixels, drawn, size.w.max(1) as usize);
                let over = under(elements, Point::from((x0, y0)), scale);
                tracing::warn!(pass = pass.name, frame = pass.compared, channels = n, most, differ = pass.differ, x0, y0, x1, y1, %over, "SCENE compare: the frame differs");
            }
            if pass.compared % SUMMARY_EVERY == 0 {
                tracing::info!(pass = pass.name, compared = pass.compared, differ = pass.differ, "SCENE compare");
            }
        }
    });
}

/// What is drawn at `at`, topmost first: the first few elements' kinds and places.
fn under(elements: &[NovaElement], at: Point<i32, Physical>, scale: f64) -> String {
    let s = Scale::from(scale);
    elements.iter().filter(|e| e.geometry(s).contains(at)).take(4).map(|e| format!("{}@{:?}", super::bench::parts::kind(e), e.geometry(s))).collect::<Vec<_>>().join(" ")
}

/// How many channels of `a` and `b` differ, and by how much at most.
fn differ(a: &[u8], b: &[u8]) -> (usize, u8) {
    let longer = a.len().abs_diff(b.len());
    a.iter().zip(b).filter(|(x, y)| x != y).fold((longer, 0), |(n, most), (x, y)| (n + 1, most.max(x.abs_diff(*y))))
}

/// The corners of the box around the pixels where `a` and `b` (RGBA rows
/// `w` pixels wide) differ, physical px: left, top, right, bottom.
fn spread(a: &[u8], b: &[u8], w: usize) -> (i32, i32, i32, i32) {
    let mut out = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (i, _) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).enumerate().filter(|(_, (x, y))| x != y) {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        out = (out.0.min(x), out.1.min(y), out.2.max(x), out.3.max(y));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::differ;

    #[test]
    fn channels_that_differ_are_counted_with_the_widest_gap() {
        assert_eq!(differ(&[1, 2, 3, 4], &[1, 2, 3, 4]), (0, 0));
        assert_eq!(differ(&[1, 2, 3, 4], &[1, 9, 3, 0]), (2, 7));
        assert_eq!(differ(&[1, 2], &[1, 2, 3]), (1, 0), "a frame of another size differs");
    }

    #[test]
    fn the_box_holds_every_pixel_that_differs() {
        // Two rows of three pixels; the middle of the first and the last of the second differ.
        let a = [0u8; 24];
        let mut b = a;
        b[5] = 1;
        b[22] = 1;
        assert_eq!(super::spread(&a, &b, 3), (1, 0, 2, 1));
    }
}
