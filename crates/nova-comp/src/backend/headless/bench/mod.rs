// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--bench N`: frame timings of the first virtual monitor, N frames each —
//! full redraws, frames with nothing changed, frames that each take one
//! drift step of the wallpaper waves (re-bake and whatever shows through
//! the windows), frames in which what is under every pane of glass
//! changed (its backdrop made again), frames of the colours easing to
//! others, as a new accent eases in: the accent, and the text of both
//! themes towards it (all text in a new colour each frame), then frames in
//! which every window drew a new buffer and nothing else changed (only
//! their content made anew in the last scene, [`render::Kept`]), and
//! frames of desktops sliding to the next one ([`crate::windows::desk_slide`]),
//! a step of the strip each. Last, where the GPU time of a full frame goes
//! ([`parts`]), glass made again in part against made whole ([`partial`]),
//! and what a wallpaper bake of each style costs ([`bake`]).
//!
//! Each frame waits for all the GPU work it asked for, so a strip of a
//! drift step, baked while the frame is built and with no damage of its
//! own, counts in its own frame. Where the driver has timer queries, the
//! GPU's own time of a frame is told apart: another program drawing on the
//! same GPU (a game, another headless run) makes the wall times longer but
//! not that. With `--screenshot`, the frame after the drift run is saved:
//! a wallpaper baked in strips mid-drift, the same in every run; and after
//! the slide run, frames of a slide a quarter, half and three quarters of
//! the way, each after a frame at rest and one on its way there (as a
//! slide goes), next to it as `NAME-slide-25.png` and so on.

use super::{write_png, Screen};
use crate::{render, state::NovaState};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            gles::{ffi, GlesRenderer},
            Bind, ExportMem,
        },
    },
    utils::Rectangle,
};
use std::{path::Path, time::Instant};

mod bake;
mod layers;
mod partial;
pub(super) mod parts;

/// GL_EXT_disjoint_timer_query.
const TIME_ELAPSED: u32 = 0x88BF;
const GPU_DISJOINT: u32 = 0x8FBB;

pub(super) fn run(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, n: usize, shot: Option<&Path>) {
    let timer = GpuTimer::new(renderer);
    for (label, age, drift) in [("full", 0, false), ("incremental", 1, false), ("drift", 1, true), ("glass", 1, false), ("recolor", 1, false), ("slide", 1, false)] {
        measure(renderer, screen, state, n, label, age, drift, timer.as_ref());
        if let Some(path) = shot.filter(|_| drift) {
            if let Err(err) = save(renderer, screen, state, path) {
                tracing::error!(%err, "bench screenshot failed");
            }
        }
        if let Some(path) = shot.filter(|_| label == "slide") {
            slide_shots(renderer, screen, state, path);
        }
    }
    content(renderer, screen, state, n);
    {
        let frame = render::frame_elements(renderer, &mut screen.chrome, state, screen.id, screen.scale, false, None);
        layers::run(renderer, screen, &frame);
    }
    if let Some(timer) = timer.as_ref() {
        parts::run(renderer, screen, state, timer);
        partial::run(renderer, screen, timer);
        bake::run(renderer, screen, state, n, timer);
    }
    if let Some(timer) = timer {
        timer.delete(renderer);
    }
}

#[allow(clippy::too_many_arguments)] // a bench step: the GPU, the screen, the state, what to measure and how
fn measure(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, n: usize, label: &str, age: usize, drift: bool, timer: Option<&GpuTimer>) {
    let (id, scale) = (screen.id, screen.scale);
    let (mut build, mut draw, mut gpu) = (Vec::new(), Vec::new(), Vec::new());
    let (glass, recolor, slide) = (label == "glass", label == "recolor", label == "slide");
    let mut last = Vec::new();
    let desk = state.wm.desktop().output(id).map_or(0, |o| o.active_workspace()) as f64;
    let accent = state.shell.theme().accent.chosen;
    let text = [&state.shell.theme().light, &state.shell.theme().dark].map(|p| [p.text, p.text_secondary]);
    // The farthest of the theme's accents from this one.
    let other = state.shell.base().accents.iter().map(|a| a.gradient).max_by(|a, b| far(accent[1], a[1]).total_cmp(&far(accent[1], b[1]))).unwrap_or(accent);
    screen.chrome.glass_made();
    let (made, _) = screen.chrome.text.made();
    for k in 0..n {
        if recolor {
            let t = (k + 1) as f32 / n as f32;
            let theme = state.shell.theme_mut();
            theme.accent.chosen = [accent[0].mix_oklab(other[0], t), accent[1].mix_oklab(other[1], t)];
            for (palette, [main, second]) in [&mut theme.light, &mut theme.dark].into_iter().zip(text) {
                (palette.text, palette.text_secondary) = (main.mix_oklab(other[1], t / 2.0), second.mix_oklab(other[1], t / 2.0));
            }
        }
        if drift {
            state.shell.ambient_mut().drift(crate::chrome::ambient::DRIFT_STEP);
        }
        if glass {
            screen.chrome.glass_stale();
        }
        if slide {
            // On its way to the desktop on the right, as a key sends it.
            state.desk_slide.pin(id, Some(desk + (k + 1) as f64 / (n + 1) as f64));
        }
        if let Some(timer) = timer {
            timer.begin(renderer);
        }
        let t0 = Instant::now();
        let elements = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, state.input.show_cursor(), None).elements;
        let t1 = Instant::now();
        let clear = render::clear_color(state);
        let mut fb = renderer.bind(&mut screen.buffer).expect("bind");
        screen.damage.render_output(renderer, &mut fb, age, &elements, clear).expect("render");
        drop(fb);
        // All of it, the strips baked while building too: with no damage
        // the frame itself has nothing to wait for.
        let _ = renderer.with_context(|gl| unsafe { gl.Finish() });
        let t2 = Instant::now();
        if let Some(ms) = timer.and_then(|t| t.end(renderer)) {
            gpu.push(ms);
        }
        screen.chrome.end_frame();
        build.push((t1 - t0).as_secs_f64() * 1000.0);
        draw.push((t2 - t1).as_secs_f64() * 1000.0);
        last = elements;
    }
    // The drift drew each frame over the last with only what changed (a
    // strip of the wallpaper and the glass over it): the screen it left
    // must be the last frame drawn whole.
    if drift {
        match (read(renderer, screen), parts::pixels(renderer, screen, &last)) {
            (Ok(a), Ok(b)) => {
                let (n, most) = a.iter().zip(&b).filter(|(x, y)| x != y).fold((0, 0), |(n, most), (x, y)| (n + 1, most.max(x.abs_diff(*y))));
                println!("BENCH drift: {n} of {} channels differ from the last frame drawn whole, by at most {most}", a.len());
            }
            (Err(err), _) | (_, Err(err)) => tracing::error!(%err, "bench: reading the frame failed"),
        }
    }
    let (b, bp) = median_p95(&mut build);
    let (d, dp) = median_p95(&mut draw);
    let gpu = if gpu.is_empty() {
        String::new()
    } else {
        let (g, gp) = median_p95(&mut gpu);
        format!(", gpu {g:.2} ms (p95 {gp:.2})")
    };
    if slide {
        state.desk_slide.pin(id, None);
    }
    let theme = state.shell.theme_mut();
    theme.accent.chosen = accent;
    for (palette, [main, second]) in [&mut theme.light, &mut theme.dark].into_iter().zip(text) {
        (palette.text, palette.text_secondary) = (main, second);
    }
    let (kept, glass_made) = screen.chrome.glass_made();
    let (text_made, text_bytes) = screen.chrome.text.made();
    let strings = (text_made - made) as f64 / n as f64;
    println!(
        "BENCH {label}: build {b:.3} ms (p95 {bp:.3}), render+gpu {d:.2} ms (p95 {dp:.2}){gpu} medians, glass {kept} kept, {:.1} made a frame, text {strings:.1} rasterized a frame, {:.1} MiB kept",
        glass_made as f64 / n as f64,
        text_bytes as f64 / (1 << 20) as f64
    );
}

/// Frames in which every window drew a new buffer and nothing else
/// changed: the time to bring the last scene up to date and lay the frame
/// out ("build"), against building the whole scene (the "full" run).
fn content(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, n: usize) {
    let (id, scale) = (screen.id, screen.scale);
    let mut kept = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, false, None).into_kept();
    let windows: Vec<_> = kept.marks.windows.iter().map(|w| w.info.id).collect();
    let mut build = Vec::new();
    for _ in 0..n {
        let t0 = Instant::now();
        if let Err(why) = kept.refresh_windows(renderer, &mut screen.chrome, state, id, scale, &windows) {
            println!("BENCH content: the scene had to be built again ({})", why.name());
            return;
        }
        let frame = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, state.input.show_cursor(), Some(kept));
        build.push(t0.elapsed().as_secs_f64() * 1000.0);
        kept = frame.into_kept();
    }
    let (b, bp) = median_p95(&mut build);
    // What the kept scene shows now against a scene built anew: the same
    // elements, in the same order, at the same places.
    let full = render::frame_elements(renderer, &mut screen.chrome, state, id, scale, state.input.show_cursor(), None).into_kept();
    let same = looks(&kept.elements, scale) == looks(&full.elements, scale);
    println!("BENCH content: build {b:.3} ms (p95 {bp:.3}) medians, {} windows, same as a full build: {}", windows.len(), if same { "yes" } else { "no" });
}

/// Each element's id, what it shows (commit) and where, first = topmost.
fn looks(elements: &[render::NovaElement], scale: f64) -> Vec<(smithay::backend::renderer::element::Id, smithay::backend::renderer::utils::CommitCounter, Rectangle<i32, smithay::utils::Physical>)> {
    use smithay::backend::renderer::element::Element;
    let s = smithay::utils::Scale::from(scale);
    elements.iter().map(|e| (e.id().clone(), e.current_commit(), e.geometry(s))).collect()
}

/// How far apart two colours are (squared RGB distance).
fn far(a: nova_theme::Color, b: nova_theme::Color) -> f32 {
    (a.r - b.r).powi(2) + (a.g - b.g).powi(2) + (a.b - b.b).powi(2)
}

/// Frames of a slide to the desktop on the right caught on its way, saved
/// next to `path` ([`run`]).
fn slide_shots(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, path: &Path) {
    let desk = state.wm.desktop().output(screen.id).map_or(0, |o| o.active_workspace()) as f64;
    for pct in [25, 50, 75] {
        let at = desk + f64::from(pct) / 100.0;
        // At rest, then a frame on the way: what a slide has drawn before.
        for pos in [None, Some(at - 0.05), Some(at)] {
            state.desk_slide.pin(screen.id, pos);
            if pos == Some(at) {
                let name = format!("{}-slide-{pct}.png", path.with_extension("").display());
                if let Err(err) = save(renderer, screen, state, Path::new(&name)) {
                    tracing::error!(%err, "bench screenshot failed");
                }
            } else {
                let _ = render::frame_elements(renderer, &mut screen.chrome, state, screen.id, screen.scale, false, None);
                screen.chrome.end_frame();
            }
        }
    }
    state.desk_slide.pin(screen.id, None);
}

/// What the screen's buffer holds.
fn read(renderer: &mut GlesRenderer, screen: &mut Screen) -> anyhow::Result<Vec<u8>> {
    let fb = renderer.bind(&mut screen.buffer)?;
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(screen.phys.into()), Fourcc::Abgr8888)?;
    Ok(renderer.map_texture(&mapping)?.to_vec())
}

/// The whole frame as it is now, saved to `path`.
fn save(renderer: &mut GlesRenderer, screen: &mut Screen, state: &mut NovaState, path: &Path) -> anyhow::Result<()> {
    let elements = render::frame_elements(renderer, &mut screen.chrome, state, screen.id, screen.scale, false, None).elements;
    let clear = render::clear_color(state);
    let mut fb = renderer.bind(&mut screen.buffer)?;
    screen.damage.render_output(renderer, &mut fb, 0, &elements, clear).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(screen.phys.into()), Fourcc::Abgr8888)?;
    write_png(path, screen.phys, renderer.map_texture(&mapping)?)?;
    screen.chrome.end_frame();
    tracing::info!(path = %path.display(), "screenshot saved");
    Ok(())
}

/// Median and 95th percentile; sorts `v`.
fn median_p95(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    (v[v.len() / 2], v[v.len() * 95 / 100])
}

/// The GPU's time of the work between `begin` and `end`, one query at a time.
pub(super) struct GpuTimer {
    query: u32,
}

impl GpuTimer {
    /// `None` when the driver has no timer queries.
    pub(super) fn new(renderer: &mut GlesRenderer) -> Option<Self> {
        renderer
            .with_context(|gl| unsafe {
                let ext = gl.GetString(ffi::EXTENSIONS);
                if ext.is_null() || !std::ffi::CStr::from_ptr(ext.cast()).to_string_lossy().split(' ').any(|e| e == "GL_EXT_disjoint_timer_query") {
                    return None;
                }
                let mut query = 0;
                gl.GenQueries(1, &mut query);
                Some(Self { query })
            })
            .ok()
            .flatten()
    }

    pub(super) fn begin(&self, renderer: &mut GlesRenderer) {
        let _ = renderer.with_context(|gl| unsafe { gl.BeginQuery(TIME_ELAPSED, self.query) });
    }

    /// Milliseconds, once the GPU is done (the caller waited for it);
    /// `None` when its clock jumped meanwhile.
    pub(super) fn end(&self, renderer: &mut GlesRenderer) -> Option<f64> {
        renderer
            .with_context(|gl| unsafe {
                gl.EndQuery(TIME_ELAPSED);
                let mut ns = 0;
                gl.GetQueryObjectuiv(self.query, ffi::QUERY_RESULT, &mut ns);
                let mut disjoint = 0;
                gl.GetIntegerv(GPU_DISJOINT, &mut disjoint);
                (disjoint == 0).then_some(ns as f64 / 1e6)
            })
            .ok()
            .flatten()
    }

    fn delete(self, renderer: &mut GlesRenderer) {
        let _ = renderer.with_context(|gl| unsafe { gl.DeleteQueries(1, &self.query) });
    }
}

#[cfg(test)]
mod tests {
    use super::median_p95;

    #[test]
    fn median_and_p95_of_frame_times() {
        let mut v: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!(median_p95(&mut v), (51.0, 96.0));
        let mut one = vec![3.0];
        assert_eq!(median_p95(&mut one), (3.0, 3.0));
    }
}
