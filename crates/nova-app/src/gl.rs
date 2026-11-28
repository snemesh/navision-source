// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GPU drawing into the window: EGL on the Wayland surface, Smithay's
//! GlesRenderer and nova-render's Canvas — the compositor's renderer —
//! redrawing only what changed since the buffer was last shown, frosted
//! glass blurring what the window drew under it; and pictures drawn once
//! into memory (a drag's icon).

use nova_paint::Prim;
use nova_anim::RectF;
use nova_render::{Backdrop, BackdropElement, Canvas, Scissor, TextureElement};
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{
            context::{GlAttributes, PixelFormatRequirements},
            display::EGLDisplayHandle,
            ffi,
            native::{EGLNativeDisplay, EGLNativeSurface, EGLPlatform},
            EGLContext, EGLDisplay, EGLError, EGLSurface,
        },
        renderer::{
            damage::OutputDamageTracker,
            element::memory::MemoryRenderBufferRenderElement,
            gles::{element::PixelShaderElement, GlesRenderer, GlesTexture},
            Bind, ExportMem, Offscreen,
        },
    },
    utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Size, Transform},
};
use std::{
    ffi::{c_int, c_void},
    sync::Arc,
};
use wayland_egl::WlEglSurface;

smithay::backend::renderer::element::render_elements! {
    pub AppElement<=GlesRenderer>;
    Shader=PixelShaderElement,
    Hollow=nova_render::Hollow<PixelShaderElement>,
    Texture=TextureElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    SharpTexture=nova_render::Sharp<TextureElement>,
    SharpMemory=nova_render::Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Backdrop=BackdropElement,
    Scissor=Scissor<AppElement>,
}

/// An app's glass holds over its shadows while they dissolve, as the
/// shell's does ([`nova_render::Underlay`]).
impl nova_render::Underlay for AppElement {
    fn is_look(&self) -> bool {
        matches!(self, AppElement::SharpTexture(e) if e.is_look())
    }
}

/// The client's `wl_display`, for EGL.
struct WaylandDisplay(*mut c_void);

// Safety: the pointer is only handed to EGL, which may use it from any thread.
unsafe impl Send for WaylandDisplay {}

impl EGLNativeDisplay for WaylandDisplay {
    fn supported_platforms(&self) -> Vec<EGLPlatform<'_>> {
        let none = || vec![ffi::egl::NONE as ffi::EGLint];
        vec![
            EGLPlatform::new(ffi::egl::PLATFORM_WAYLAND_KHR, "PLATFORM_WAYLAND_KHR", self.0, none(), &["EGL_KHR_platform_wayland"]),
            EGLPlatform::new(ffi::egl::PLATFORM_WAYLAND_EXT, "PLATFORM_WAYLAND_EXT", self.0, none(), &["EGL_EXT_platform_wayland"]),
        ]
    }
}

/// The window's `wl_egl_window`, for EGL.
struct NativeWindow(WlEglSurface);

// Safety: `create` hands EGL the live `wl_egl_window` this owns.
unsafe impl EGLNativeSurface for NativeWindow {
    unsafe fn create(&self, display: &Arc<EGLDisplayHandle>, config_id: ffi::egl::types::EGLConfig) -> Result<*const c_void, EGLError> {
        let attributes = [ffi::egl::RENDER_BUFFER as c_int, ffi::egl::BACK_BUFFER as c_int, ffi::egl::NONE as c_int];
        // Safety: the display and config are valid (the caller's contract)
        // and the window pointer lives as long as `self`.
        let surface = unsafe { ffi::egl::CreatePlatformWindowSurfaceEXT(display.handle, config_id, self.0.ptr() as *mut _, attributes.as_ptr()) };
        if surface.is_null() {
            Err(EGLError::BadNativeWindow)
        } else {
            Ok(surface)
        }
    }

    fn resize(&self, width: i32, height: i32, dx: i32, dy: i32) -> bool {
        self.0.resize(width, height, dx, dy);
        true
    }
}

#[derive(Debug)]
pub struct GlError(pub String);

impl std::fmt::Display for GlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GlError {}

fn err(what: &str, e: impl std::fmt::Debug) -> GlError {
    GlError(format!("{what}: {e:?}"))
}

/// What changed in the window, for one size and scale: since the last
/// frame (`changes`, so a frame that changes nothing never touches EGL's
/// buffers), and since the buffer EGL hands back was shown (`shown`).
struct Damage {
    changes: OutputDamageTracker,
    shown: OutputDamageTracker,
    px: (i32, i32),
    scale: f64,
}

impl Damage {
    fn new(px: (i32, i32), scale: f64) -> Self {
        // EGL's origin is the bottom left: the output is flipped.
        let tracker = || OutputDamageTracker::new(px, Scale::from(scale), Transform::Flipped180);
        Self { changes: tracker(), shown: tracker(), px, scale }
    }

    /// Whether `elements` (top first) differ from the last frame's.
    fn changed<E: smithay::backend::renderer::element::Element>(&mut self, elements: &[E]) -> bool {
        // Age 1: against the frame before. A tracker without a mode cannot
        // tell: then the frame is drawn.
        self.changes.damage_output(1, elements).map_or(true, |(damage, _)| damage.is_some_and(|d| !d.is_empty()))
    }
}

/// The window's GPU state.
pub struct Gl {
    display: EGLDisplay,
    surface: EGLSurface,
    renderer: GlesRenderer,
    pub canvas: Canvas,
    backdrop: Backdrop,
    /// Damage of the buffers EGL hands back, for this size and scale.
    damage: Option<Damage>,
    size: (i32, i32),
    /// A frame was drawn: the context is current with the surface.
    drawn: bool,
}

/// EGL on the connection whose `wl_display` is `display`, and a context
/// for the window: the slow part of making the GPU ready (the driver
/// loads), which needs no window yet ([`crate::gl_start`]). The context is
/// current on no thread.
///
/// # Safety
/// `display` must stay valid as long as the returned values.
pub unsafe fn egl(display: *mut c_void) -> Result<(EGLDisplay, EGLContext), GlError> {
    // Safety: the caller keeps the display alive.
    let egl = unsafe { EGLDisplay::new(WaylandDisplay(display)) }.map_err(|e| err("EGL display", e))?;
    // 8-bit alpha: the body is see-through where the compositor's frame
    // shows (a 10-bit config has only 2 bits of it). No depth or stencil.
    let format = PixelFormatRequirements { depth_bits: None, stencil_bits: None, ..PixelFormatRequirements::_8_bit() };
    // GLES 3 where the GPU has it; the shaders are all ES 1.00, so a GPU
    // with GLES 2 alone (old Intel, some ARM boards) draws the same — the
    // compositor itself asks for no more. Before, such a machine showed the
    // desktop and every NovaOS window died with «cannot draw the window».
    let with = |version| EGLContext::new_with_config(&egl, GlAttributes { version, profile: None, debug: false, vsync: false }, format);
    let context = with((3, 0))
        .or_else(|err| {
            tracing::info!(?err, "no GLES 3 context: trying GLES 2");
            with((2, 0))
        })
        .map_err(|e| err("EGL context", e))?;
    let _ = context.unbind();
    Ok((egl, context))
}

/// Say once in the log what this program draws with. A program can land
/// on llvmpipe while the compositor is on the card — NVIDIA without its
/// Wayland EGL library — and the card's driver name in /sys tells nothing
/// of it: every window is then drawn on the CPU and uploaded, and a log
/// from that machine must show it (#1630). The glass stays the
/// compositor's: on a server of Remote Navision the programs draw so by
/// design, and the client's GPU draws the picture.
fn said_renderer(renderer: &mut GlesRenderer) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        use smithay::backend::renderer::gles::ffi;
        let name = renderer.with_context(|gl| {
            // Safety: the context is current inside `with_context`; GetString
            // returns a static NUL-terminated string or null.
            let ptr = unsafe { gl.GetString(ffi::RENDERER) };
            if ptr.is_null() {
                return String::new();
            }
            // Safety: non-null, NUL-terminated, owned by the GL implementation.
            unsafe { std::ffi::CStr::from_ptr(ptr.cast()) }.to_string_lossy().into_owned()
        });
        match name {
            Ok(name) if nova_render::gpu::is_software_renderer(&name) => {
                tracing::info!(gl_renderer = %name, "gpu: this program draws on the CPU (no GL driver of a card for Wayland programs here)")
            }
            Ok(name) => tracing::info!(gl_renderer = %name, "gpu: drawing with"),
            Err(err) => tracing::warn!(?err, "gpu: cannot read the GL renderer"),
        }
    });
}

impl Gl {
    /// The window's drawing on `surface` (the raw `wl_surface` pointer of
    /// the connection `egl` was made on, [`egl`]), `px` pixels large.
    ///
    /// # Safety
    /// The surface and the connection must stay valid as long as the returned value.
    /// `ahead`: the text and icons of the first frame, made on the CPU before.
    pub unsafe fn new((egl, context): (EGLDisplay, EGLContext), surface: *mut c_void, px: (i32, i32), ahead: nova_render::Ahead) -> Result<Self, GlError> {
        // Safety: the caller keeps the surface alive.
        let window = unsafe { WlEglSurface::new_from_raw(surface.cast(), px.0.max(1), px.1.max(1)) }.map_err(|e| err("wl_egl_window", e))?;
        let pixel_format = context.pixel_format().ok_or_else(|| GlError("EGL config without a pixel format".into()))?;
        // Safety: the config comes from this display's context.
        let surface = unsafe { EGLSurface::new(&egl, pixel_format, context.config_id(), NativeWindow(window)) }.map_err(|e| err("EGL surface", e))?;
        let _ = context.unbind();
        // Safety: the context is not current anywhere else.
        let mut renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| err("GLES renderer", e))?;
        said_renderer(&mut renderer);
        let canvas = Canvas::from_ahead(&mut renderer, ahead).map_err(|e| err("shaders", e))?;
        let backdrop = Backdrop::new(&mut renderer).map_err(|e| err("shaders", e))?;
        Ok(Self { display: egl, surface, renderer, canvas, backdrop, damage: None, size: px, drawn: false })
    }

    /// Draw `prims` (logical coordinates at `scale`) into a buffer of `px`
    /// pixels. When anything changed, `before_swap` runs (ask for a frame
    /// callback there) and the buffer is shown; returns whether it was.
    pub fn render(&mut self, prims: &[Prim], px: (i32, i32), scale: f64, before_swap: impl FnOnce()) -> Result<bool, GlError> {
        if px != self.size {
            self.surface.resize(px.0, px.1, 0, 0);
            self.size = px;
        }
        if self.damage.as_ref().is_none_or(|d| d.px != px || d.scale != scale) {
            self.damage = Some(Damage::new(px, scale));
        }
        let mut elements: Vec<AppElement> = Vec::with_capacity(prims.len());
        let backdrop = &mut self.backdrop;
        let clips = self.canvas.draw(&mut self.renderer, prims, scale, &mut elements, &mut |renderer, _, prim, out| {
            if let Prim::Backdrop { id, rect, style } = prim {
                out.extend(backdrop.element(renderer, out.iter(), id, *rect, style, scale).map(AppElement::from));
            }
        });
        let mut elements = clipped(elements, &clips, scale);
        // Prims run back to front, the damage tracker wants the top first.
        elements.reverse();
        let damage = self.damage.as_mut().expect("set above");
        if !damage.changed(&elements) {
            // Nothing to show: EGL's back buffer is left alone. Taken and
            // not swapped, it would keep the window's old size through the
            // next resize (Mesa resizes a held buffer only at the swap after
            // it): the old picture squeezed into the new size, or a grey band.
            self.canvas.end_frame();
            self.backdrop.end_frame();
            return Ok(false);
        }
        // EGL tells a buffer's age only while the surface is current (the
        // canvas may have just drawn into a texture), and not before the
        // first frame.
        let age = if self.drawn {
            // Safety: the context is this thread's and the surface belongs to its display.
            match unsafe { self.renderer.egl_context().make_current_with_surface(&self.surface) } {
                Ok(()) => self.surface.buffer_age().unwrap_or(0).max(0) as usize,
                Err(_) => 0,
            }
        } else {
            0
        };
        let tracker = &mut self.damage.as_mut().expect("set above").shown;
        let damage = (|| {
            let mut target = self.renderer.bind(&mut self.surface).map_err(|e| err("bind", e))?;
            let out = tracker.render_output(&mut self.renderer, &mut target, age, &elements, [0.0f32; 4]).map_err(|e| err("render", e))?;
            Ok::<_, GlError>(out.damage.cloned())
        })()
        .inspect_err(|_| {
            // The frame is lost: the next one draws everything.
            self.damage = None;
        })?;
        self.canvas.end_frame();
        self.backdrop.end_frame();
        if !self.drawn {
            // Never block in eglSwapBuffers waiting for the compositor (a
            // window on another desktop gets no frame callbacks): the app
            // paces itself with frame callbacks.
            // Safety: the context is current with this surface after `bind`.
            unsafe { ffi::egl::SwapInterval(self.display.get_display_handle().handle, 0) };
            self.drawn = true;
        }
        let Some(damage) = damage.filter(|d| !d.is_empty()) else { return Ok(false) };
        let mut flipped: Vec<Rectangle<i32, Physical>> = damage.iter().map(|r| Rectangle::new((r.loc.x, px.1 - r.loc.y - r.size.h).into(), r.size)).collect();
        before_swap();
        self.surface.swap_buffers(Some(&mut flipped)).map_err(|e| err("swap", e))?;
        Ok(true)
    }

    /// The surface was shown another buffer (a scene's 1×1 one): the next
    /// frame draws and swaps all of the window, even one like the last.
    pub fn redraw_all(&mut self) {
        self.damage = None;
    }

    /// Draw `prims` alone, on transparency, into `px` pixels of memory:
    /// RGBA, premultiplied, rows top first. The window's buffer is left as
    /// it is.
    pub fn picture(&mut self, prims: &[Prim], px: (i32, i32), scale: f64) -> Result<Vec<u8>, GlError> {
        let mut elements: Vec<AppElement> = Vec::with_capacity(prims.len());
        let clips = self.canvas.draw(&mut self.renderer, prims, scale, &mut elements, &mut |_, _, _, _| {});
        let mut elements = clipped(elements, &clips, scale);
        elements.reverse();
        let size: Size<i32, BufferCoords> = px.into();
        let mut texture: GlesTexture = self.renderer.create_buffer(Fourcc::Abgr8888, size).map_err(|e| err("picture buffer", e))?;
        let mapping = {
            let mut fb = self.renderer.bind(&mut texture).map_err(|e| err("bind", e))?;
            let mut tracker = OutputDamageTracker::new(px, Scale::from(scale), Transform::Normal);
            tracker.render_output(&mut self.renderer, &mut fb, 0, &elements, [0.0f32; 4]).map_err(|e| err("render", e))?;
            self.renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).map_err(|e| err("read-back", e))?
        };
        let pixels = self.renderer.map_texture(&mapping).map_err(|e| err("read-back", e))?.to_vec();
        Ok(pixels)
    }
}

/// `elements` with those drawn under a [`Prim::Clip`] (`clips`: where in
/// them each began, as the canvas tells) cut to its rect, and those wholly
/// outside it gone.
fn clipped(elements: Vec<AppElement>, clips: &[(usize, Option<RectF>)], scale: f64) -> Vec<AppElement> {
    if clips.iter().all(|(_, c)| c.is_none()) {
        return elements;
    }
    let mut out = Vec::with_capacity(elements.len());
    let mut marks = clips.iter().peekable();
    let mut clip = None;
    for (i, e) in elements.into_iter().enumerate() {
        while let Some((_, c)) = marks.next_if(|(at, _)| *at <= i) {
            clip = c.map(|r| physical(r, scale));
        }
        match clip {
            None => out.push(e),
            Some(rect) => out.extend(Scissor::new(e, rect, Scale::from(scale)).map(AppElement::from)),
        }
    }
    out
}

/// `rect` (logical) in whole physical pixels, its edges each rounded to the
/// nearest.
fn physical(rect: RectF, scale: f64) -> Rectangle<i32, Physical> {
    let px = |v: f32| (v as f64 * scale).round() as i32;
    let (x0, y0) = (px(rect.x), px(rect.y));
    Rectangle::new((x0, y0).into(), ((px(rect.x + rect.w) - x0).max(0), (px(rect.y + rect.h) - y0).max(0)).into())
}

#[cfg(test)]
mod tests {
    use super::Damage;
    use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};

    fn element(buffer: &SolidColorBuffer) -> SolidColorRenderElement {
        SolidColorRenderElement::from_buffer(buffer, (10, 10), 1.0, 1.0, smithay::backend::renderer::element::Kind::Unspecified)
    }

    #[test]
    fn a_frame_that_changes_nothing_is_not_drawn() {
        let mut damage = Damage::new((200, 100), 1.0);
        let mut buffer = SolidColorBuffer::new((50, 20), [1.0, 0.0, 0.0, 1.0]);
        assert!(damage.changed(&[element(&buffer)]), "the first frame is drawn");
        assert!(!damage.changed(&[element(&buffer)]), "the same again: nothing to draw");
        buffer.set_color([0.0, 1.0, 0.0, 1.0]);
        assert!(damage.changed(&[element(&buffer)]), "a new colour is drawn");
        assert!(!damage.changed(&[element(&buffer)]));
        assert!(damage.changed::<SolidColorRenderElement>(&[]), "an element gone is drawn");
    }

    #[test]
    fn a_place_one_of_two_alike_left_is_drawn_again() {
        // One texture drawn twice is one element id at two places, as a
        // chat's name in the header and in its first message. The header's
        // renamed to a shorter one, drawn where the old name was in the list:
        // the message keeps its place and index, and the old name's tail
        // past the new one must be drawn again, or its pixels stay (#846).
        let kind = smithay::backend::renderer::element::Kind::Unspecified;
        let old = SolidColorBuffer::new((60, 20), [1.0, 0.0, 0.0, 1.0]);
        let new = SolidColorBuffer::new((20, 20), [0.0, 0.0, 1.0, 1.0]);
        let ground = SolidColorBuffer::new((200, 100), [1.0, 1.0, 1.0, 1.0]);
        let el = |b: &SolidColorBuffer, x: i32, y: i32| SolidColorRenderElement::from_buffer(b, (x, y), 1.0, 1.0, kind);
        let mut damage = Damage::new((200, 100), 1.0);
        assert!(damage.changed(&[el(&old, 10, 10), el(&old, 100, 60), el(&ground, 0, 0)]));
        assert!(!damage.changed(&[el(&old, 10, 10), el(&old, 100, 60), el(&ground, 0, 0)]), "both where they were: nothing to draw");
        let frame = [el(&new, 10, 10), el(&old, 100, 60), el(&ground, 0, 0)];
        let (rects, _) = damage.changes.damage_output(1, &frame).expect("a mode");
        let rects = rects.cloned().unwrap_or_default();
        let tail = smithay::utils::Rectangle::<i32, smithay::utils::Physical>::new((30, 10).into(), (40, 20).into());
        let left = smithay::utils::Rectangle::subtract_rects_many(std::iter::once(tail), rects.iter().copied());
        assert!(left.is_empty(), "the old name's tail is drawn again: {rects:?} leaves {left:?}");
    }

    #[test]
    fn a_new_size_draws_everything() {
        let buffer = SolidColorBuffer::new((50, 20), [1.0, 0.0, 0.0, 1.0]);
        let mut damage = Damage::new((200, 100), 1.0);
        damage.changed(&[element(&buffer)]);
        let mut damage = Damage::new((300, 100), 1.0);
        assert!(damage.changed(&[element(&buffer)]), "a fresh tracker for the new size sees all of it");
    }
}
