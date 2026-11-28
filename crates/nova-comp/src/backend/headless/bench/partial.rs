// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--bench`'s proof and price of glass made again in part
//! ([`nova_render::Backdrop`]): a frosted pane over a patterned window in
//! which one line changes, as a terminal under glass prints. The frame
//! drawn after the change with only the damage the glass reports must
//! show what a frame drawn whole shows, and the GPU time of the backdrop
//! made in part is set against one made whole.

use super::{GpuTimer, Screen};
use nova_anim::RectF;
use nova_render::{Backdrop, BackdropElement};
use nova_paint::BackdropStyle;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{solid::SolidColorRenderElement, Id, Kind},
            gles::GlesRenderer,
            utils::CommitCounter,
            Bind, Color32F, ExportMem,
        },
    },
    render_elements,
    utils::{Physical, Rectangle, Transform},
};

render_elements! {
    Part<=GlesRenderer>;
    Glass=BackdropElement,
    Solid=SolidColorRenderElement,
}

/// Rows the window under the glass is cut into, and the one that changes.
const ROWS: i32 = 40;
const CHANGED: i32 = 23;
/// Frames timed of each kind.
const FRAMES: usize = 20;

/// The window under the glass: rows of colours, row [`CHANGED`] in `tint`
/// at `commit`, bottom first.
fn window(rows: &[Id], glass: Rectangle<i32, Physical>, tint: f32, commit: CommitCounter) -> Vec<SolidColorRenderElement> {
    let h = glass.size.h / ROWS;
    rows.iter()
        .enumerate()
        .map(|(i, id)| {
            let i = i as i32;
            let at = Rectangle::new((glass.loc.x - 60 + (i % 3) * 40, glass.loc.y + i * h).into(), (glass.size.w, h).into());
            let k = (i * 37 % 11) as f32 / 10.0;
            let (color, commit) = if i == CHANGED { (Color32F::new(tint, 1.0 - tint, 0.3, 1.0), commit) } else { (Color32F::new(k, 0.5 * k, 1.0 - k, 1.0), CommitCounter::default()) };
            SolidColorRenderElement::new(id.clone(), at, commit, color, Kind::Unspecified)
        })
        .collect()
}

pub(super) fn run(renderer: &mut GlesRenderer, screen: &mut Screen, timer: &GpuTimer) {
    let scale = screen.scale;
    let (w, h) = (screen.phys.0 as f64 / scale, screen.phys.1 as f64 / scale);
    // A window's frost, as a terminal's, over most of the screen.
    let rect = RectF::new((w * 0.2) as f32, (h * 0.2) as f32, (w * 0.6) as f32, (h * 0.6) as f32);
    let style = BackdropStyle::frosted(12.0, 24.0, 1.4, nova_theme::Color::rgba(0.9, 0.9, 0.92, 1.0));
    let glass = nova_render::snap_rect(rect, scale);
    let rows: Vec<Id> = (0..ROWS).map(|_| Id::new()).collect();
    let (Ok(mut parts), Ok(mut whole)) = (Backdrop::new(renderer), Backdrop::new(renderer)) else {
        println!("BENCH partial: no backdrop");
        return;
    };
    let mut commit = CommitCounter::default();
    let mut tracker = OutputDamageTracker::new(screen.phys, scale, Transform::Normal);
    let mut frame = |renderer: &mut GlesRenderer, backdrop: &mut Backdrop, tracker: &mut OutputDamageTracker, age: usize, tint: f32, commit: CommitCounter| -> Option<Vec<u8>> {
        let under = window(&rows, glass, tint, commit);
        let pane = backdrop.element(renderer, under.iter().rev(), "pane", rect, &style, scale)?;
        backdrop.end_frame();
        let mut elements: Vec<Part> = vec![pane.into()];
        elements.extend(under.into_iter().rev().map(Part::from));
        let mut fb = renderer.bind(&mut screen.buffer).ok()?;
        tracker.render_output(renderer, &mut fb, age, &elements, [0.0, 0.0, 0.0, 1.0]).ok()?;
        let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(screen.phys.into()), Fourcc::Abgr8888).ok()?;
        renderer.map_texture(&mapping).ok().map(<[u8]>::to_vec)
    };
    // Drawn whole, then the line changed: drawn with what is damaged only.
    let first = frame(renderer, &mut parts, &mut tracker, 0, 0.0, commit);
    parts.parts();
    commit.increment();
    let after = frame(renderer, &mut parts, &mut tracker, 1, 1.0, commit);
    let made_in_part = parts.parts();
    let fresh = frame(renderer, &mut whole, &mut OutputDamageTracker::new(screen.phys, scale, Transform::Normal), 0, 1.0, commit);
    match (first, after, fresh) {
        (Some(_), Some(a), Some(b)) => {
            let (n, most) = a.iter().zip(&b).filter(|(x, y)| x != y).fold((0, 0), |(n, most), (x, y)| (n + 1, most.max(x.abs_diff(*y))));
            println!("BENCH partial: made in part {made_in_part}, {n} of {} channels differ from a frame drawn whole, by at most {most}", a.len());
        }
        _ => println!("BENCH partial: a frame failed"),
    }
    // The price: frames in which the line changed, the glass made in
    // part, against frames in which it was made whole (all of the pane
    // redrawn, and what is over it), each drawn over the last.
    let mut timed = |backdrop: &mut Backdrop, stale: bool| -> Vec<f64> {
        let mut tracker = OutputDamageTracker::new(screen.phys, scale, Transform::Normal);
        let mut ms = Vec::new();
        for k in 0..=FRAMES {
            commit.increment();
            let under = window(&rows, glass, (k % 2) as f32, commit);
            if stale {
                backdrop.stale();
            }
            timer.begin(renderer);
            let Some(pane) = backdrop.element(renderer, under.iter().rev(), "pane", rect, &style, scale) else { break };
            let mut elements: Vec<Part> = vec![pane.into()];
            elements.extend(under.into_iter().rev().map(Part::from));
            if let Ok(mut fb) = renderer.bind(&mut screen.buffer) {
                let _ = tracker.render_output(renderer, &mut fb, if k == 0 { 0 } else { 1 }, &elements, [0.0, 0.0, 0.0, 1.0]);
            }
            let _ = renderer.with_context(|gl| unsafe { gl.Finish() });
            // The first frame draws everything: not counted.
            if let (Some(t), true) = (timer.end(renderer), k > 0) {
                ms.push(t);
            }
            backdrop.end_frame();
        }
        ms
    };
    let mut part_ms = timed(&mut parts, false);
    let mut whole_ms = timed(&mut whole, true);
    if part_ms.is_empty() || whole_ms.is_empty() {
        println!("BENCH partial: no frames timed");
        return;
    }
    let (p, pp) = super::median_p95(&mut part_ms);
    let (q, qp) = super::median_p95(&mut whole_ms);
    println!("BENCH partial: frames with a line changed under a {}x{} pane: glass made in part {p:.3} ms (p95 {pp:.3}), made whole {q:.3} ms (p95 {qp:.3}) (gpu medians)", glass.size.w, glass.size.h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::element::Element;

    #[test]
    fn one_row_of_the_window_changes_and_the_rest_stand() {
        let rows: Vec<Id> = (0..ROWS).map(|_| Id::new()).collect();
        let glass = Rectangle::new((300, 200).into(), (2000, 1200).into());
        let mut commit = CommitCounter::default();
        let before = window(&rows, glass, 0.0, commit);
        commit.increment();
        let after = window(&rows, glass, 1.0, commit);
        let s = smithay::utils::Scale::from(1.0);
        let changed: Vec<usize> = before.iter().zip(&after).enumerate().filter(|(_, (a, b))| a.current_commit() != b.current_commit()).map(|(i, _)| i).collect();
        assert_eq!(changed, vec![CHANGED as usize]);
        let (top, bottom) = (after[0].geometry(s), after[ROWS as usize - 1].geometry(s));
        assert_eq!(top.loc.y, glass.loc.y);
        assert!(bottom.loc.y + bottom.size.h <= glass.loc.y + glass.size.h, "rows stay under the glass");
    }
}
