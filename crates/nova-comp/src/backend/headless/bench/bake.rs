// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--bench`'s price of a wallpaper bake: each wallpaper style of the
//! theme, in its colours of the mode shown, baked whole for the screen
//! (a new look, as a change of wallpaper or theme bakes it) by a painter
//! of its own, timed on the GPU and on the wall clock.

use super::{median_p95, GpuTimer, Screen};
use crate::state::NovaState;
use nova_render::{Painter, WallpaperLook};
use nova_theme::Mode;
use smithay::backend::renderer::gles::GlesRenderer;
use std::time::Instant;

pub(super) fn run(renderer: &mut GlesRenderer, screen: &Screen, state: &NovaState, n: usize, timer: &GpuTimer) {
    let Ok(mut painter) = Painter::new(renderer) else { return };
    let theme = state.shell.theme();
    let mode = state.shell.mode();
    let base = theme.palette(mode).wallpaper_base;
    let size = (screen.phys.0 as f32 / screen.scale as f32, screen.phys.1 as f32 / screen.scale as f32);
    let mut styles = Vec::new();
    for w in &theme.wallpapers {
        if styles.contains(&w.style) {
            continue;
        }
        styles.push(w.style);
        let look = WallpaperLook::of(w, base, mode);
        let (mut gpu, mut wall) = (Vec::new(), Vec::new());
        for k in 0..n.max(2) {
            // Every bake a new look: the base a hair off and back.
            let mut look = look;
            look.base.r = (base.r - (k % 2) as f32 / 255.0).max(0.0);
            timer.begin(renderer);
            let t0 = Instant::now();
            let _ = painter.wallpaper(renderer, size, &look, 0.0, state.settings.dust(), screen.scale, 1.0);
            let _ = renderer.with_context(|gl| unsafe { gl.Finish() });
            wall.push(t0.elapsed().as_secs_f64() * 1000.0);
            if let Some(ms) = timer.end(renderer) {
                gpu.push(ms);
            }
            painter.end_frame();
        }
        let (w_ms, w_p95) = median_p95(&mut wall);
        let gpu = if gpu.is_empty() {
            String::new()
        } else {
            let (g, gp) = median_p95(&mut gpu);
            format!(", gpu {g:.2} ms (p95 {gp:.2})")
        };
        println!("BENCH bake {:?} ({}, {}x{}): wall {w_ms:.2} ms (p95 {w_p95:.2}){gpu} medians", w.style, if mode == Mode::Dark { "dark" } else { "light" }, screen.phys.0, screen.phys.1);
    }
}
