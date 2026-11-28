// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--bench`'s breakdown of a full frame: each element of the scene drawn
//! where the frame draws it, bottom first, over what the elements above it
//! leave visible (their opaque regions cut away, as the damage tracker
//! does), timed on the GPU one by one. The times are summed by kind (the
//! wallpaper, glass, windows, shaders of the shell, textures) and the
//! costliest elements are named with their size: where a frame's GPU time
//! goes, before guessing what to make cheaper. First, the proof that glass
//! finished once ([`nova_render::Backdrop::finished`]) shows the pixels it
//! showed drawn live. The same again within each
//! window's frame: a frame in which the window drew all of itself anew, as
//! a list that scrolls does.

use super::{GpuTimer, Screen};
use crate::{render, state::NovaState};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{Element, RenderElement},
            gles::GlesRenderer,
            Bind, Color32F, ExportMem, Frame, Renderer,
        },
    },
    utils::{Physical, Rectangle, Scale, Transform},
};
use std::collections::BTreeMap;

/// The costliest elements named one by one.
const NAMED: usize = 8;

pub(super) fn run(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, timer: &GpuTimer) {
    let (id, scale) = (screen.id, screen.scale);
    // Every pane made anew and drawn as it is made, then the same scene
    // with its glass finished: the pixels must not change.
    screen.chrome.glass_stale();
    let live = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, false, None).into_kept();
    screen.chrome.end_frame();
    let before = pixels(renderer, screen, &live.elements);
    let kept = finished(renderer, screen, state, live);
    match (before, pixels(renderer, screen, &kept.elements)) {
        (Ok(a), Ok(b)) => {
            let (n, most) = a.iter().zip(&b).filter(|(x, y)| x != y).fold((0, 0), |(n, most), (x, y)| (n + 1, most.max(x.abs_diff(*y))));
            println!("BENCH finished: {} of {} channels differ from glass drawn live, by at most {most}", n, a.len());
        }
        (Err(err), _) | (_, Err(err)) => tracing::error!(%err, "bench: reading the frame failed"),
    }
    let all = Rectangle::<i32, Physical>::from_size(screen.phys.into());
    let mut times = timed(renderer, screen, &kept.elements, all, timer);
    report("parts", "a full frame", &mut times, NAMED);
    // A frame in which one window drew all of itself anew (a list
    // scrolled): what is under it and over it, within its frame.
    for w in &kept.marks.windows {
        let f = w.info.frame;
        let at = |v: f32| (f64::from(v) * scale).round() as i32;
        let frame = Rectangle::new((at(f.x), at(f.y)).into(), (at(f.x + f.w) - at(f.x), at(f.y + f.h) - at(f.y)).into());
        let Some(clip) = frame.intersection(all) else { continue };
        let mut times = timed(renderer, screen, &kept.elements, clip, timer);
        report("window", &format!("window {} {}x{} changed whole", w.info.app_id, clip.size.w, clip.size.h), &mut times, NAMED / 2);
    }
}

/// `kept` as the frames of windows that draw anew bring it up to date in
/// place, a few frames on: the glass under them finished.
fn finished(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, mut kept: render::Kept) -> render::Kept {
    let (id, scale) = (screen.id, screen.scale);
    let windows: Vec<_> = kept.marks.windows.iter().map(|w| w.info.id).collect();
    for _ in 0..3 {
        if kept.refresh_windows(renderer, &mut screen.chrome, state, id, scale, &windows).is_err() {
            kept = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, false, None).into_kept();
        }
        screen.chrome.end_frame();
    }
    kept
}

/// `elements` drawn whole into the screen's buffer, read back.
pub(super) fn pixels<E: smithay::backend::renderer::element::RenderElement<GlesRenderer>>(renderer: &mut GlesRenderer, screen: &mut Screen, elements: &[E]) -> anyhow::Result<Vec<u8>> {
    let all = Rectangle::<i32, Physical>::from_size(screen.phys.into());
    let mut fb = renderer.bind(&mut screen.buffer)?;
    let mut damage = OutputDamageTracker::new(all.size, screen.scale, Transform::Normal);
    damage.render_output(renderer, &mut fb, 0, elements, [0.0, 0.0, 0.0, 1.0]).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(screen.phys.into()), Fourcc::Abgr8888)?;
    Ok(renderer.map_texture(&mapping)?.to_vec())
}

/// Each of `elements` (first = topmost) drawn bottom first where it shows
/// within `clip`, timed: its kind, place, pixels drawn and milliseconds.
fn timed(renderer: &mut GlesRenderer, screen: &mut Screen, elements: &[render::NovaElement], clip: Rectangle<i32, Physical>, timer: &GpuTimer) -> Vec<(&'static str, Rectangle<i32, Physical>, i32, f64)> {
    let s = Scale::from(screen.scale);
    let all = Rectangle::<i32, Physical>::from_size(screen.phys.into());
    let shown = visible(elements, s, clip);
    let mut fb = renderer.bind(&mut screen.buffer).expect("bind");
    let mut times = Vec::new();
    {
        let mut frame = renderer.render(&mut fb, all.size, Transform::Normal).expect("render");
        let _ = frame.clear(Color32F::BLACK, &[all]);
        let _ = frame.finish();
    }
    for (e, rects) in elements.iter().zip(&shown).rev() {
        if rects.is_empty() {
            continue;
        }
        let dst = e.geometry(s);
        let damage: Vec<_> = rects.iter().map(|r| Rectangle::new(r.loc - dst.loc, r.size)).collect();
        timer.begin(renderer);
        let mut frame = renderer.render(&mut fb, all.size, Transform::Normal).expect("render");
        let _ = e.draw(&mut frame, e.src(), dst, &damage, &[]);
        let _ = frame.finish();
        if let Some(ms) = timer.end(renderer) {
            let px: i32 = rects.iter().map(|r| r.size.w * r.size.h).sum();
            times.push((kind(e), dst, px, ms));
        }
        let _ = renderer.with_context(|gl| unsafe { gl.Finish() });
    }
    times
}

/// `times` summed by kind as `BENCH label: …`, then the costliest `named`.
fn report(label: &str, what: &str, times: &mut [(&'static str, Rectangle<i32, Physical>, i32, f64)], named: usize) {
    let total: f64 = times.iter().map(|t| t.3).sum();
    let mut by: BTreeMap<&str, (usize, i64, f64)> = BTreeMap::new();
    for (k, _, px, ms) in times.iter() {
        let e = by.entry(k).or_default();
        *e = (e.0 + 1, e.1 + i64::from(*px), e.2 + ms);
    }
    let kinds: Vec<String> = by.iter().map(|(k, (n, px, ms))| format!("{k} {n}× {:.1} Mpx {ms:.2} ms", *px as f64 / 1e6)).collect();
    println!("BENCH {label}: {total:.2} ms for {what}, {} elements: {}", times.len(), kinds.join(", "));
    times.sort_by(|a, b| b.3.total_cmp(&a.3));
    for (k, dst, px, ms) in times.iter().take(named) {
        println!("BENCH part: {k} {}x{} at {},{}: {:.1} Mpx drawn, {ms:.3} ms", dst.size.w, dst.size.h, dst.loc.x, dst.loc.y, *px as f64 / 1e6);
    }
}

/// Of each element (first = topmost), what shows of it in `all`: its
/// place less the opaque regions of those above it.
fn visible<E: Element>(elements: &[E], s: Scale<f64>, all: Rectangle<i32, Physical>) -> Vec<Vec<Rectangle<i32, Physical>>> {
    let mut opaque: Vec<Rectangle<i32, Physical>> = Vec::new();
    elements
        .iter()
        .map(|e| {
            let g = e.geometry(s);
            let shown = g.intersection(all).map_or_else(Vec::new, |g| Rectangle::subtract_rects_many(vec![g], opaque.iter().copied()));
            opaque.extend(e.opaque_regions(s).into_iter().map(|r| Rectangle::new(r.loc + g.loc, r.size)));
            shown
        })
        .collect()
}

/// What kind of element `e` is, by the variant it is drawn as.
pub(in crate::backend::headless) fn kind(e: &render::NovaElement) -> &'static str {
    use render::NovaElement as N;
    match e {
        N::Surface(_) | N::Clipped(_) | N::Rescaled(_) | N::Dialog(_) => "window",
        N::Shader(_) | N::Hollow(_) => "shader",
        N::Texture(_) | N::SharpTexture(_) | N::Revealed(_) => "texture",
        N::Memory(_) | N::SharpMemory(_) => "memory",
        N::Tint(_) => "tint",
        N::Glass(_) => "glass",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::{
        element::{Id, Kind},
        utils::{CommitCounter, OpaqueRegions},
    };
    use smithay::utils::Buffer;

    struct Block {
        id: Id,
        at: Rectangle<i32, Physical>,
        opaque: bool,
    }

    impl Element for Block {
        fn id(&self) -> &Id {
            &self.id
        }
        fn current_commit(&self) -> CommitCounter {
            CommitCounter::default()
        }
        fn src(&self) -> Rectangle<f64, Buffer> {
            Rectangle::from_size((1.0, 1.0).into())
        }
        fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
            self.at
        }
        fn opaque_regions(&self, _: Scale<f64>) -> OpaqueRegions<i32, Physical> {
            if self.opaque { OpaqueRegions::from_slice(&[Rectangle::from_size(self.at.size)]) } else { OpaqueRegions::default() }
        }
        fn kind(&self) -> Kind {
            Kind::Unspecified
        }
    }

    #[test]
    fn what_lies_under_an_opaque_element_is_not_counted() {
        let block = |x, w, opaque| Block { id: Id::new(), at: Rectangle::new((x, 0).into(), (w, 10).into()), opaque };
        // Topmost first: an opaque half over a see-through half over the whole.
        let all = Rectangle::from_size((100, 10).into());
        let els = [block(0, 50, true), block(25, 50, false), block(0, 100, true)];
        let shown = visible(&els, Scale::from(1.0), all);
        let px = |v: &Vec<Rectangle<i32, Physical>>| v.iter().map(|r| r.size.w * r.size.h).sum::<i32>();
        assert_eq!(shown.iter().map(px).collect::<Vec<_>>(), [500, 250, 500], "the see-through one hides nothing");
    }
}
