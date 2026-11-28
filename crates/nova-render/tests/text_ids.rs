// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A clipped string is the same element whatever is drawn before it: a
//! highlight elsewhere in a scrolled list does not renumber its rows.
use nova_anim::RectF;
use nova_paint::{PlateStyle, Prim, TextStyle};
use nova_render::{Canvas, Hollow, Sharp, TextureElement};
use nova_theme::Color;
use smithay::backend::{egl::{EGLContext, EGLDevice, EGLDisplay}, renderer::{
    element::{memory::MemoryRenderBufferRenderElement, Element, Id},
    gles::{element::PixelShaderElement, GlesRenderer},
}};

smithay::backend::renderer::element::render_elements! {
    El<=GlesRenderer>;
    Shader=PixelShaderElement,
    Hollow=Hollow<PixelShaderElement>,
    Texture=TextureElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    SharpTexture=Sharp<TextureElement>,
    SharpMemory=Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>,
}

fn renderer() -> Option<GlesRenderer> {
    let device = std::panic::catch_unwind(EGLDevice::enumerate).ok()?.ok()?.find(EGLDevice::is_software)?;
    // SAFETY: the display owns the device and the new context is not current elsewhere.
    let display = unsafe { EGLDisplay::new(device) }.ok()?;
    let context = EGLContext::new(&display).ok()?;
    unsafe { GlesRenderer::new(context) }.ok()
}

/// The ids of the strings drawn for `prims`, in their order.
fn text_ids(canvas: &mut Canvas, r: &mut GlesRenderer, prims: &[Prim]) -> Vec<Id> {
    let mut out: Vec<El> = Vec::new();
    canvas.draw(r, prims, 1.0, &mut out, &mut |_, _, _, _| {});
    canvas.end_frame();
    out.iter().filter(|e| matches!(e, El::SharpTexture(_))).map(|e| e.id().clone()).collect()
}

#[test]
fn a_clipped_string_keeps_its_element_when_a_prim_comes_before_it() {
    let Some(mut r) = renderer() else {
        eprintln!("skipped: no software EGL");
        return;
    };
    let mut canvas = Canvas::new(&mut r, "Inter", "JetBrains Mono").unwrap();
    let style = TextStyle { size: 14.0, weight: 400, color: Color::hex(0x202020), mono: false, read: 0, tracking: 0.0, italic: false };
    let row = |y: f32| Prim::Text { pos: (10.0, y), text: "Строка списка".into(), style };
    let hover = Prim::Plate { id: "hover".into(), rect: RectF::new(300.0, 0.0, 20.0, 20.0), style: PlateStyle::fill(4.0, Color::WHITE, Color::WHITE) };
    let clip = Prim::Clip(Some(RectF::new(0.0, 0.0, 400.0, 300.0)));
    let a = text_ids(&mut canvas, &mut r, &[clip.clone(), row(10.0)]);
    let b = text_ids(&mut canvas, &mut r, &[clip.clone(), hover.clone(), row(10.0)]);
    assert_eq!(a, b, "a plate before a clipped row gave the row a new element: damage on every frame");
    // Two rows that say the same are two elements, each its own over the frames.
    let two = text_ids(&mut canvas, &mut r, &[clip.clone(), row(10.0), row(40.0)]);
    assert_eq!(two.len(), 2);
    assert_ne!(two[0], two[1], "the same words twice are two elements");
    assert_eq!(two, text_ids(&mut canvas, &mut r, &[clip, hover, row(10.0), row(40.0)]));
}
