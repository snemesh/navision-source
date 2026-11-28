// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's GPU: a wgpu surface (Metal on a Mac) and the NovaOS
//! renderer drawing into it. A frame is drawn only when something changed
//! and shown when it drew something; the surface waits for the display
//! (`Fifo`), so the app never draws faster than the screen refreshes.
//! NovaOS's apps' windows are drawn with its resources ([`Gpu::scenes`]).

use crate::scenes::Scenes;
use nova_render_wgpu::{Raster, Renderer, Scene, Uncover};
use std::sync::Arc;
use winit::window::Window;

/// How many frames a new window that says it is hidden is asked again
/// before it showed one: on a Mac the first frames come before the window
/// is on screen, and `Occluded(false)` does not always follow, so the
/// window stayed empty until it was resized by hand. About half a second
/// at 60 Hz, which is long past a window's opening; one that stays hidden
/// longer (opened on another Space) waits for `Occluded(false)`, focus or a
/// resize, and does not spin while nobody sees it.
const FIRST_TRIES: u32 = 30;

/// What a frame of the window ([`Gpu::draw`]) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// A new picture went on the glass.
    Shown,
    /// Nothing changed: nothing new to show.
    Same,
    /// Nothing went on the glass (hidden, or the surface was set up
    /// again); `again`: the caller must ask for another frame.
    Missed { again: bool },
}

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// The surface was reconfigured: its images hold nothing yet.
    fresh: bool,
    /// Frames the window has said it is hidden for before it showed its
    /// first ([`FIRST_TRIES`]).
    hidden_first: u32,
    /// The window has shown a frame.
    presented: bool,
    /// The last frame drew the old theme over the new one: the next shows
    /// how much of it is left, though nothing else changed.
    uncovering: bool,
}

impl Gpu {
    /// The GPU for `window`; `Err` with words for the person when there is
    /// none it can draw with.
    pub fn new(window: Arc<Window>, raster: Box<dyn Raster>) -> Result<Self, String> {
        let descriptor = wgpu::InstanceDescriptor { backends: wgpu::Backends::all(), ..wgpu::InstanceDescriptor::new_without_display_handle() };
        let instance = wgpu::Instance::new(descriptor);
        let size = window.inner_size();
        let surface = instance.create_surface(window).map_err(|e| format!("окно без GPU: {e}"))?;
        let options = wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options)).map_err(|e| format!("нет GPU: {e}"))?;
        let info = adapter.get_info();
        tracing::info!(name = %info.name, backend = ?info.backend, "remote: GPU");
        let descriptor = wgpu::DeviceDescriptor { label: Some("remote navision"), ..Default::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| format!("GPU не открылся: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        // The renderer draws in sRGB-encoded values, as NovaOS does: a
        // format without the sRGB suffix keeps them as they are.
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).or_else(|| caps.formats.first().copied()).ok_or("окно без форматов")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let renderer = Renderer::new(&device, &queue, format, raster);
        Ok(Self { surface, device, queue, config, renderer, fresh: true, hidden_first: 0, presented: false, uncovering: false })
    }

    /// The window is now `width` × `height` physical px.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (w, h) = (width.max(1), height.max(1));
        if (w, h) != (self.config.width, self.config.height) {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
            self.fresh = true;
        }
    }

    /// What draws app windows from their scenes, with this renderer's
    /// device, raster and caches.
    pub fn scenes(&self) -> Scenes {
        Scenes::new(&self.renderer)
    }

    /// Keep what the window shows now, the frame before a theme changes:
    /// the next frames draw it over the new theme as [`Gpu::draw`]'s
    /// `uncover` says.
    pub fn keep_old(&mut self) {
        self.renderer.keep_old();
    }

    /// Draw `scene` where it changed and show it, with the old theme over
    /// it as `uncover` says; nothing when nothing changed. `again` when the
    /// window took no frame and the caller must ask for another: the
    /// first frames of a new window on a Mac can come before the window
    /// is ready, and a frame not asked for again never comes, since the
    /// loop sleeps until an event.
    #[must_use]
    pub fn draw(&mut self, scene: &Scene<'_>, uncover: Option<Uncover>) -> Frame {
        let start = std::time::Instant::now();
        let damage = self.renderer.render(scene);
        // The app windows drew before the screen: the frame of the Mac is drawn.
        self.renderer.end_frame();
        let was = std::mem::replace(&mut self.uncovering, uncover.is_some());
        self.renderer.uncover(uncover);
        if damage.is_empty() && !self.fresh && !was && !self.uncovering {
            return Frame::Same;
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            // Hidden: the window says when it shows again (`Occluded(false)`),
            // and the frame then is drawn whole. A new window is asked
            // again a few times ([`FIRST_TRIES`]).
            wgpu::CurrentSurfaceTexture::Occluded => {
                self.fresh = true;
                self.hidden_first += u32::from(!self.presented);
                return Frame::Missed { again: !self.presented && self.hidden_first <= FIRST_TRIES };
            }
            other => {
                // Lost or outdated (the window moved to another screen): set
                // it up again; the next frame draws it whole.
                tracing::debug!(?other, "remote: the surface is reconfigured");
                self.surface.configure(&self.device, &self.config);
                self.fresh = true;
                return Frame::Missed { again: true };
            }
        };
        let view = frame.texture.create_view(&Default::default());
        self.renderer.present(&view, self.config.format);
        self.queue.present(frame);
        self.fresh = false;
        self.presented = true;
        // wall time: how long the draw took, not motion
        let ms = start.elapsed().as_secs_f32() * 1e3; // wall time
        tracing::trace!(rects = damage.len(), ms, "remote: a frame drawn");
        Frame::Shown
    }
}
