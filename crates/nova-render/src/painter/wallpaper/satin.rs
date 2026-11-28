// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Baking the wallpaper's drifting satin: its folds into a texture of a
//! resolution of their own, then the screen's rows from it with the grain
//! and the still stars, a strip of rows at a time.

use super::*;
use smithay::backend::renderer::gles::ffi;

/// The satin is baked into a texture of at most this many texels and drawn
/// over the screen from there. Its folds are hundreds of pixels across and
/// their sheen tens, so a texel per 4×4 pixels of a 4K screen cannot be
/// seen (a drift frame at 4K×1.5 differs from one baked at 2×2 by 2/255 at
/// most, 0.23 on average), while each texel costs a few dozen sines: baked
/// per pixel, one drift step took 10 ms of the iGPU at 4K and 40 ms at 8K;
/// at 2×2 a third of a step still took 0.9 ms of it, at 4×4 0.2.
const SATIN_TEXELS: i64 = 960 * 540;

/// Pixels per satin texel each way on a screen of `px` pixels: the fewest
/// that keep the satin within [`SATIN_TEXELS`].
fn satin_step(px: (i32, i32)) -> i32 {
    let area = px.0.max(1) as i64 * px.1.max(1) as i64;
    let mut step = 1;
    while area > SATIN_TEXELS * step * step {
        step += 1;
    }
    step as i32
}

/// The satin texture's size for a screen of `px` pixels.
fn satin_size(px: (i32, i32)) -> (i32, i32) {
    let step = satin_step(px);
    ((px.0.max(1) + step - 1) / step, (px.1.max(1) + step - 1) / step)
}

/// How many satin rows, of `satin`, the first `rows` rows of a screen
/// `height` rows high are filtered from: a row reads the satin row under it
/// too, and one more keeps the GPU's rounding of where it reads covered.
fn satin_rows(rows: i32, height: i32, satin: i32) -> i32 {
    if rows >= height {
        return satin;
    }
    ((rows as i64 * satin as i64 / height.max(1) as i64) as i32 + 2).min(satin)
}

/// The satin's baker: its folds at their own resolution, then the screen's
/// rows from them, a strip per frame while it drifts.
pub(super) struct Satin;

impl Bake for Satin {
    fn bake(&self, painter: &mut Painter, renderer: &mut GlesRenderer, look: &Look<'_>, next: &mut WallTexture, rows: i32) -> Result<(), GlesError> {
        painter.bake_satin(renderer, look, next, rows)
    }

    fn preview<'a>(&self, programs: &'a WallPrograms) -> &'a GlesPixelProgram {
        &programs.preview
    }
}

impl Painter {
    /// Bake up to `rows` more rows of the wallpaper into `next`, at its
    /// phase: first the satin rows they are filtered from, then the rows
    /// themselves, with the grain and the still stars over the satin.
    fn bake_satin(&mut self, renderer: &mut GlesRenderer, look: &Look<'_>, next: &mut WallTexture, rows: i32) -> Result<(), GlesError> {
        let px = look.px;
        let still = self.still(renderer, look)?;
        let wall = self.wall_programs(renderer)?;
        let size = satin_size(px);
        let mut satin = self.satin_texture(renderer, size)?;
        let rows = (next.rows + rows).min(px.1);
        let satin_rows = satin_rows(rows, px.1, size.1);
        let cs = &look.colors;
        // A strip is cut by the scissor, not drawn as a smaller quad: the
        // whole quad interpolates the same coordinates into every pixel, so
        // a strip comes out bit-identical to the same rows of a whole bake
        // and no seam shows between strips.
        // Smithay's projection puts row r of the texture at GL window y = r.
        if satin_rows > next.satin {
            let full = Rectangle::<f64, Buffer>::from_size((size.0 as f64, size.1 as f64).into());
            let dest = Rectangle::<i32, Physical>::from_size(size.into());
            let mut target = renderer.bind(&mut satin)?;
            let mut frame = renderer.render(&mut target, dest.size, Transform::Normal)?;
            let from = next.satin;
            frame.with_context(|gl| unsafe { gl.Scissor(0, from, size.0, satin_rows - from) })?;
            frame.render_pixel_shader_to(
                &wall.satin,
                full,
                dest,
                full.size.to_i32_round(),
                None,
                1.0,
                &[
                    Uniform::new("px_scale", 1.0f32),
                    Uniform::new("px_size", (px.0 as f32, px.1 as f32)),
                    u4("c0", cs[0]),
                    u4("c1", cs[1]),
                    u4("c2", cs[2]),
                    u4("c3", cs[3]),
                    u4("c4", cs[4]),
                    Uniform::new("time", next.time),
                    Uniform::new("dark", if look.dark { 1.0f32 } else { 0.0 }),
                ],
            )?;
            let _ = frame.finish()?;
            next.satin = satin_rows;
        }
        if rows <= next.rows {
            return Ok(());
        }
        let full = Rectangle::<f64, Buffer>::from_size((px.0 as f64, px.1 as f64).into());
        let dest = Rectangle::<i32, Physical>::from_size(px.into());
        let (from, satin_id) = (next.rows, satin.tex_id());
        let mut target = renderer.bind(&mut next.texture)?;
        let mut frame = renderer.render(&mut target, dest.size, Transform::Normal)?;
        // The satin on the second unit: Smithay binds only the first.
        frame.with_context(|gl| unsafe {
            gl.Scissor(0, from, px.0, rows - from);
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, satin_id);
            gl.ActiveTexture(ffi::TEXTURE0);
        })?;
        // Opaque, so drawn without blending: nothing needs clearing first.
        frame.render_texture_from_to(
            &still,
            full,
            dest,
            &[dest],
            &[dest],
            Transform::Normal,
            1.0,
            Some(&wall.finish),
            &[Uniform::new("satin", 1i32), Uniform::new("px_size", (px.0 as f32, px.1 as f32))],
        )?;
        frame.with_context(|gl| unsafe {
            gl.ActiveTexture(ffi::TEXTURE1);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.ActiveTexture(ffi::TEXTURE0);
        })?;
        let _ = frame.finish()?;
        next.rows = rows;
        Ok(())
    }

    /// The satin's texture of `size`: the one of the last bake when it has
    /// the size, else a new one. Only one bake is under way at a time.
    fn satin_texture(&mut self, renderer: &mut GlesRenderer, size: (i32, i32)) -> Result<GlesTexture, GlesError> {
        let size: Size<i32, Buffer> = size.into();
        if let Some(texture) = self.wall.satin.as_ref().filter(|t| t.size() == size) {
            return Ok(texture.clone());
        }
        self.wall.satin = None;
        // Half floats keep the light over 1, which the grain may bring back
        // under it; a GPU that cannot draw into them gets bytes.
        let texture = match new_satin(renderer, Fourcc::Abgr16161616f, size) {
            Ok(texture) => texture,
            Err(err) => {
                tracing::debug!(?err, "no half-float satin texture");
                new_satin(renderer, Fourcc::Abgr8888, size)?
            }
        };
        self.wall.satin = Some(texture.clone());
        Ok(texture)
    }
}

/// A satin texture: cleared once (the satin is blended over it, and new
/// memory may hold NaN), filtered and clamped at its edges when read.
fn new_satin(renderer: &mut GlesRenderer, format: Fourcc, size: Size<i32, Buffer>) -> Result<GlesTexture, GlesError> {
    let mut texture: GlesTexture = renderer.create_buffer(format, size)?;
    {
        let out: Size<i32, Physical> = (size.w, size.h).into();
        let mut target = renderer.bind(&mut texture)?;
        let mut frame = renderer.render(&mut target, out, Transform::Normal)?;
        frame.clear(Color32F::TRANSPARENT, &[Rectangle::from_size(out)])?;
        let _ = frame.finish()?;
    }
    let id = texture.tex_id();
    renderer.with_context(|gl| unsafe {
        gl.BindTexture(ffi::TEXTURE_2D, id);
        for (name, value) in [(ffi::TEXTURE_MIN_FILTER, ffi::LINEAR), (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR), (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE), (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE)] {
            gl.TexParameteri(ffi::TEXTURE_2D, name, value as i32);
        }
        gl.BindTexture(ffi::TEXTURE_2D, 0);
    })?;
    Ok(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_satin_stays_within_its_texels() {
        assert_eq!(satin_size((960, 540)), (960, 540), "a small screen bakes it per pixel");
        assert_eq!(satin_size((1920, 1080)), (960, 540), "1080p: a texel per 2×2 pixels");
        assert_eq!(satin_size((1366, 768)), (683, 384));
        assert_eq!(satin_size((3840, 2160)), (960, 540), "4K: a texel per 4×4 pixels");
        assert_eq!(satin_size((2560, 1440)), (854, 480), "rounded up, the last texel covers the edge");
        assert_eq!(satin_size((7680, 4320)), (960, 540));
        assert_eq!(satin_size((5120, 2880)), (854, 480));
        assert_eq!(satin_size((0, 0)), (1, 1));
        for px in [(1920, 1200), (2560, 1600), (3440, 1440), (5120, 1440), (6016, 3384)] {
            let (w, h) = satin_size(px);
            assert!((w as i64 - 1) * (h as i64 - 1) <= SATIN_TEXELS, "{px:?}");
        }
    }

    #[test]
    fn a_strip_has_the_satin_it_is_filtered_from() {
        for (height, satin) in [(2160, 1080), (1440, 720), (1080, 1080), (2880, 960), (4320, 1080), (1081, 541)] {
            let mut last = 0;
            for rows in 1..=height {
                let have = satin_rows(rows, height, satin);
                assert!(have >= last, "{height}: never fewer");
                last = have;
                // Bilinear filtering of the last row reads these two satin rows.
                let t = (rows as f64 - 0.5) * satin as f64 / height as f64 - 0.5;
                let under = (t.floor() as i32 + 1).min(satin - 1);
                assert!(under < have, "{height} rows {rows}: satin row {under} not baked ({have})");
            }
            assert_eq!(satin_rows(height, height, satin), satin);
        }
    }
}
