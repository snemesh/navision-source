// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Drawing a frame: the GL surface at the window's size and scale, frame
//! callbacks, and the timer for the app's next redraw deadline. As a
//! scene for the remote viewer ([`super::scene`]) a frame rasters only
//! when the scene says so; else its commit keeps the buffer, or shows a
//! 1×1 one stretched over a new size.

use super::{
    probe,
    scene::{Drawn, Pixels},
    Client,
};
use crate::{gl::Gl, Look};
use smithay_client_toolkit::{
    compositor::CompositorHandler,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        client::{
            protocol::{
                wl_output::{self, WlOutput},
                wl_shm,
                wl_surface::WlSurface,
            },
            Connection, Proxy, QueueHandle,
        },
    },
    shm::slot::SlotPool,
};
use std::time::Instant;

impl Client {
    pub(super) fn draw(&mut self) {
        let Some(surface) = self.surface().cloned() else { return };
        let (w, h) = self.size;
        let scale = self.scale();
        let px = ((w as f64 * scale).round() as i32, (h as f64 * scale).round() as i32);
        // The app's px: the window's divided by the zoom, drawn that much
        // larger ([`super::zoom`]); without a zoom the two are the same.
        let app_size = self.app_size();
        let (shown_scale, scale) = (scale, scale * self.zoom);
        self.start.mark(super::startup::Step::Configured);
        // A new accent easing in wants the next frame as well.
        let now = Instant::now();
        // With NOVA_MOTION_FRAMES (a headless check that reads a motion
        // frame by frame) every frame drawn moves the app's motion one step,
        // however long it took, as the compositor's frames do
        // (`nova_anim::clock`); otherwise nothing happens here.
        nova_anim::clock::frame_drawn(now);
        let recoloring = self.looks.tick(now);
        let look = Look { size: app_size, theme: &self.looks.theme, mode: self.looks.mode, focused: self.focused, scale, now, motion: self.looks.motion, strip: self.app_strip() };
        let mut prims = Vec::with_capacity(512);
        if self.gl.is_none() {
            // The frame is laid out, and its strings and icons rasterized,
            // on the CPU while EGL may still be coming up ([`nova_render::Ahead`]).
            let mut ahead = nova_render::Ahead::new(&look.theme.fonts.ui, &look.theme.fonts.mono);
            let fonts = self.app.fonts();
            ahead.text.set_families(fonts.read, fonts.mono, &look.theme.fonts.mono);
            self.scene.draw(|| self.app.draw(&look, &mut ahead.text, &mut prims));
            ahead.prepare(&prims, scale);
            self.start.mark(super::startup::Step::Ahead);
            // Made ready since the start ([`crate::gl_start`]); after a reconnect, here.
            let egl = match self.egl.take() {
                Some(start) => start.finish(&self.conn),
                None => crate::gl_start::now(&self.conn),
            };
            // Safety: the connection and the surface outlive `gl`, which
            // is dropped first (see `setup` and `close`).
            match egl.and_then(|egl| unsafe { Gl::new(egl, surface.id().as_ptr().cast(), px, ahead) }) {
                Ok(gl) => {
                    self.gl = Some(gl);
                    self.start.mark(super::startup::Step::Gl);
                }
                Err(err) => {
                    tracing::error!(%err, "cannot draw the window");
                    self.exit = true;
                    return;
                }
            }
        }
        if self.shown != Some(((w, h), shown_scale)) {
            // The buffer is drawn at the real resolution and shown at the
            // window's logical size.
            match &self.viewport {
                Some(v) => v.set_destination(w as i32, h as i32),
                None => surface.set_buffer_scale(self.int_scale),
            }
            self.shown = Some(((w, h), shown_scale));
        }
        let Some(gl) = self.gl.as_mut() else { return };
        // The first frame was laid out above.
        if prims.is_empty() {
            let fonts = self.app.fonts();
            gl.canvas.text.set_families(fonts.read, fonts.mono, &look.theme.fonts.mono);
            self.scene.draw(|| self.app.draw(&look, &mut gl.canvas.text, &mut prims));
        }
        // A layer surface's input region and layer go with the frame's commit.
        let restated = self.sync_input();
        self.scene.scaled(scale);
        self.scene.motion(self.looks.motion);
        let drawn = self.scene.frame(&prims, (app_size.0.round() as u32, app_size.1.round() as u32), now);
        // The commit shows this scene frame (applied on it), of the socket
        // of this `wanted`.
        if let (Some(seq), Some(epoch), Some(object)) = (drawn.seq, self.scene.epoch(), &self.scene_object) {
            object.frame(seq, epoch);
        }
        let qh = self.qh.clone();
        let shown = match self.pixels(drawn, &surface) {
            Pixels::Raster => {
                // On a virtual GPU glass is a matte fill, not a blur ([`nova_render::gpu`]);
                // the scene keeps its blur, the Mac draws it on its own GPU.
                let plain = self.looks.plain_glass();
                let Some(gl) = self.gl.as_mut() else { return };
                let glass = if plain { nova_render::gpu::without_blur(&prims) } else { std::borrow::Cow::Borrowed(&prims[..]) };
                match gl.render(&glass, px, scale, || {
                    surface.frame(&qh, surface.clone());
                }) {
                    Ok(shown) => shown,
                    Err(err) => {
                        tracing::warn!(%err, "frame failed");
                        false
                    }
                }
            }
            // The frame goes as a scene only: a commit of nothing new, or
            // of the 1×1 buffer, still asks for the next frame.
            Pixels::Keep | Pixels::OnePixel => {
                surface.frame(&qh, surface.clone());
                surface.commit();
                true
            }
        };
        if shown && !self.frame_pending && self.first_frame {
            self.first_frame = false;
            let ms = self.start.since_start().as_secs_f64() * 1000.0;
            let steps = self.start.finish().unwrap_or_default();
            tracing::info!(ms = format!("{ms:.1}"), size = ?(w, h), scale, %steps, "first frame shown");
        }
        self.frame_pending |= shown;
        if drawn.seq.is_some() && !shown {
            // A raster that changed nothing: its commit carries the tag.
            surface.frame(&qh, surface.clone());
            surface.commit();
            self.frame_pending = true;
        } else if restated && !shown {
            surface.commit();
        }
        if drawn.access {
            self.publish_access(&prims);
        }
        if self.probe.on() {
            let nodes = self.app.access(&prims);
            let frame = probe::Frame { size: app_size, scale, min_size: self.config.min_size, mode: self.looks.mode, prims: &prims, nodes: &nodes };
            if let Some(gl) = self.gl.as_mut() {
                self.probe.show(&frame, &mut gl.canvas.text);
            }
        }
        // So does whatever the app has moving.
        self.dirty = recoloring || self.app.animating();
        // A deadline ahead ([`crate::App::redraw_at`]) waits for the
        // callback as well, even after a frame drawn the same as the last
        // (a reading that changed nothing on screen): a surface nobody sees
        // hears none and stops, where it went on reading once a second.
        let ahead = self.app.redraw_at().is_some();
        if (self.dirty || ahead) && !self.frame_pending {
            // Nothing new to show while something moves: its step was under
            // a pixel (a notch's tail, a spring's). The next frame still waits
            // for the compositor's callback, asked with a commit of nothing
            // new, or the motion would stop short until the next event (#627);
            // a window that is not shown hears none, so it does not tick.
            surface.frame(&qh, surface.clone());
            surface.commit();
            self.frame_pending = true;
        }
        if let (Some(token), Some(activation)) = (self.startup_token.take(), &self.activation) {
            // The window is up: let the launch's token bring it forward.
            activation.activate::<Client>(&surface, token);
        }
    }

    /// What this frame's commit shows: a raster, or as a scene the buffer
    /// it has, or a 1×1 buffer stretched over a new size (attached here;
    /// without a viewport to stretch it, or the buffer, a raster).
    fn pixels(&mut self, drawn: Drawn, surface: &WlSurface) -> Pixels {
        if drawn.pixels != Pixels::OnePixel {
            return drawn.pixels;
        }
        if self.viewport.is_none() {
            return Pixels::Raster;
        }
        if self.one_pixel.is_none() {
            let made = SlotPool::new(4, &self.shm).map_err(|e| e.to_string()).and_then(|mut pool| {
                // Clear: the body's pixels come with the raster at rest.
                let (buffer, canvas) = pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888).map_err(|e| e.to_string())?;
                canvas.fill(0);
                Ok((pool, buffer))
            });
            match made {
                Ok(made) => self.one_pixel = Some(made),
                Err(err) => {
                    tracing::warn!(%err, "no 1×1 buffer for the resize; the window rasters each size");
                    return Pixels::Raster;
                }
            }
        }
        let Some((_, buffer)) = &self.one_pixel else { return Pixels::Raster };
        // The same buffer every time: its pixel never changes, so it is
        // attached again while the compositor still holds it.
        surface.attach(Some(buffer.wl_buffer()), 0, 0);
        surface.damage_buffer(0, 0, 1, 1);
        // The next raster draws all of the window, even at a size it had.
        if let Some(gl) = self.gl.as_mut() {
            gl.redraw_all();
        }
        Pixels::OnePixel
    }

    /// Keep one timer for the next redraw deadline: the app's, or the
    /// scene's raster at rest.
    pub(super) fn arm_deadline(&mut self) {
        let want = due([self.app.redraw_at(), self.scene.rest_at()].into_iter().flatten().min(), self.dirty, Instant::now());
        if self.deadline.as_ref().map(|(at, _)| *at) == want {
            return;
        }
        if let Some((_, token)) = self.deadline.take() {
            self.handle.remove(token);
        }
        let Some(at) = want else { return };
        match self.handle.insert_source(Timer::from_deadline(at), |_, _, c: &mut Client| {
            c.deadline = None;
            c.dirty = true;
            TimeoutAction::Drop
        }) {
            Ok(token) => self.deadline = Some((at, token)),
            Err(err) => tracing::warn!(error = %err.error, "no redraw timer"),
        }
    }
}

/// The deadline worth a timer: `want`, unless it has passed and the redraw
/// it is for is asked already (`dirty`). A window that cannot draw yet (it
/// waits for its frame callback: hidden, on another desk) keeps its passed
/// deadline until it does, and a timer armed for the past fires at once,
/// again and again: a core at 100 % until the window shows.
fn due(want: Option<Instant>, dirty: bool, now: Instant) -> Option<Instant> {
    want.filter(|at| !(dirty && *at <= now))
}

impl CompositorHandler for Client {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, factor: i32) {
        if factor != self.int_scale {
            self.int_scale = factor.max(1);
            self.dirty = true;
        }
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {
        self.frame_pending = false;
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}

    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

#[cfg(test)]
mod tests {
    use super::due;
    use std::time::{Duration, Instant};

    #[test]
    fn a_passed_deadline_is_not_armed_again_while_its_redraw_waits() {
        let now = Instant::now();
        let (past, ahead) = (now - Duration::from_secs(1), now + Duration::from_secs(1));
        assert_eq!(due(Some(ahead), false, now), Some(ahead), "a deadline ahead wakes the window");
        assert_eq!(due(Some(ahead), true, now), Some(ahead), "also while another redraw waits");
        assert_eq!(due(Some(past), false, now), Some(past), "passed and nobody asked for the redraw: asked at once");
        assert_eq!(due(Some(past), true, now), None, "passed and asked: nothing to wake for until the window draws");
        assert_eq!(due(Some(now), true, now), None);
        assert_eq!(due(None, true, now), None);
    }
}
