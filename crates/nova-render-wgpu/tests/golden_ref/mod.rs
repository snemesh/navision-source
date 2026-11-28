// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The reference: prims drawn by nova-render through Smithay's GLES
//! renderer on Mesa's software EGL device, into memory, as NovaOS's apps
//! and compositor draw them (`nova-app/src/gl.rs`, `Gl::picture`).

use nova_paint::{Prim, WallpaperLook};
use nova_render::{Backdrop, BackdropElement, Canvas, TextureElement};
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{
            damage::OutputDamageTracker,
            element::memory::MemoryRenderBufferRenderElement,
            gles::{element::PixelShaderElement, GlesRenderer, GlesTexture},
            Bind, ExportMem, Offscreen,
        },
    },
    utils::{Buffer, Rectangle, Scale, Size, Transform},
};

smithay::backend::renderer::element::render_elements! {
    pub Ref<=GlesRenderer>;
    Shader=PixelShaderElement,
    Hollow=nova_render::Hollow<PixelShaderElement>,
    Texture=TextureElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    SharpTexture=nova_render::Sharp<TextureElement>,
    SharpMemory=nova_render::Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Backdrop=BackdropElement,
}

impl nova_render::Underlay for Ref {}

/// `prims` over `wall` (the desktop's wallpaper, with star dust twinkling
/// at `dust` when that is given) on a screen of `size` logical px at
/// `scale`: RGBA rows, top first. `None` without a software EGL device.
pub fn draw(prims: &[Prim], wall: Option<WallpaperLook>, dust: Option<f32>, size: (f32, f32), scale: f64) -> Option<Vec<u8>> {
    if !egl_loads() {
        return None;
    }
    let device = EGLDevice::enumerate().ok()?.find(EGLDevice::is_software)?;
    // Safety: the device lives as long as the display made of it.
    let display = unsafe { EGLDisplay::new(device) }.ok()?;
    let context = EGLContext::new(&display).ok()?;
    // Safety: the context is current nowhere else.
    let mut renderer = unsafe { GlesRenderer::new(context) }.ok()?;
    let mut canvas = Canvas::new(&mut renderer, "Inter", "JetBrains Mono").ok()?;
    let mut backdrop = Backdrop::new(&mut renderer).ok()?;
    let mut elements: Vec<Ref> = Vec::new();
    if let Some(look) = wall {
        let w = canvas.painter.wallpaper(&mut renderer, size, &look, 0.0, dust.is_some(), scale, 1.0);
        elements.extend(w.into_iter().rev().map(Ref::from));
        // Over the wallpaper, as the compositor lists them (`render/wallpaper.rs`).
        if let Some(time) = dust {
            elements.extend(canvas.painter.stars(size, look.dark, time, scale).into_iter().map(Ref::from));
        }
    }
    canvas.draw(&mut renderer, prims, scale, &mut elements, &mut |renderer, _, prim, out| {
        if let Prim::Backdrop { id, rect, style } = prim {
            out.extend(backdrop.element(renderer, out.iter(), id, *rect, style, scale).map(Ref::from));
        }
    });
    elements.reverse();
    let px = ((f64::from(size.0) * scale).round() as i32, (f64::from(size.1) * scale).round() as i32);
    let buffer: Size<i32, Buffer> = px.into();
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer).ok()?;
    let mapping = {
        let mut fb = renderer.bind(&mut texture).ok()?;
        let mut tracker = OutputDamageTracker::new(px, Scale::from(scale), Transform::Normal);
        tracker.render_output(&mut renderer, &mut fb, 0, &elements, [0.0f32; 4]).ok()?;
        renderer.copy_framebuffer(&fb, Rectangle::from_size(buffer), Fourcc::Abgr8888).ok()?
    };
    Some(renderer.map_texture(&mapping).ok()?.to_vec())
}

/// Whether libEGL is there: Smithay loads it on first use and panics
/// without it (a CI runner with no Mesa EGL), so that is tried quietly first.
fn egl_loads() -> bool {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let loads = std::panic::catch_unwind(|| EGLDevice::enumerate().is_ok()).unwrap_or(false);
    std::panic::set_hook(hook);
    loads
}
