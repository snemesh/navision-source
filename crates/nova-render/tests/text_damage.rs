// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Growing scenes must preserve old text through partial damage and buffer reuse.
use nova_anim::RectF;
use nova_paint::{PlateStyle, Prim, TextStyle};
use nova_render::{Canvas, Scissor, Sharp, TextureElement};
use nova_theme::Color;
use smithay::{backend::{allocator::Fourcc, egl::{EGLContext, EGLDevice, EGLDisplay}, renderer::{
    damage::OutputDamageTracker, element::memory::MemoryRenderBufferRenderElement,
    gles::{element::PixelShaderElement, GlesRenderer, GlesTexture}, Bind, ExportMem, Offscreen,
}}, utils::{Buffer, Rectangle, Size, Transform}};

smithay::backend::renderer::element::render_elements! {
    Element<=GlesRenderer>;
    Shader=PixelShaderElement,
    Hollow=nova_render::Hollow<PixelShaderElement>,
    Texture=TextureElement,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    SharpTexture=Sharp<TextureElement>,
    SharpMemory=Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Scissor=Scissor<Element>,
}

fn renderer() -> Option<GlesRenderer> {
    let device = std::panic::catch_unwind(EGLDevice::enumerate).ok()?.ok()?.find(EGLDevice::is_software)?;
    // SAFETY: the display owns the device and the new context is not current elsewhere.
    let display = unsafe { EGLDisplay::new(device) }.ok()?;
    let context = EGLContext::new(&display).ok()?;
    unsafe { GlesRenderer::new(context) }.ok()
}

fn prims(frame: usize, fog: bool) -> Vec<Prim> {
    let style = TextStyle { size: 18.0, weight: 400, color: Color::hex(0x202020),
        mono: false, read: 0, tracking: 0.0, italic: false };
    let text = |s: &str, x, y| Prim::Text { pos: (x, y), text: s.into(), style };
    let mut p = vec![Prim::Plate { id: "ground".into(), rect: RectF::new(0.0, 0.0, 420.0, 180.0),
        style: PlateStyle::fill(0.0, Color::WHITE, Color::WHITE) }];
    // Change the prim slot without changing any pixels of the old text.
    p.extend((0..(frame / 5) % 7).map(|_| Prim::TextEffect { blur: 0.0 }));
    p.push(Prim::Clip(Some(RectF::new(0.0, 0.0, 420.0, 180.0))));
    p.extend([text("Записать отчёт", 30.0, 20.0), text("Ответить", 30.0, 50.0)]);
    // Invisible changing runs create narrow damage through the middle of
    // old glyphs, without covering their pixels. A missing partial redraw
    // erases pieces of the labels even when a full screenshot looks right.
    let ghost = TextStyle { color: Color::TRANSPARENT, ..style };
    p.extend([(83.0, 20.0), (57.0, 50.0)].map(|pos| Prim::Text {
        pos, text: format!("{frame}xx"), style: ghost,
    }));
    // A status indicator changes too, as the plan does while streaming.
    p.push(Prim::Plate { id: "status".into(), rect: RectF::new(10.0, 20.0, 9.0, 9.0),
        style: PlateStyle::fill(0.0, Color::hex(if frame.is_multiple_of(2) { 0x888888 } else { 0x555555 }), Color::WHITE) });
    let run = "Новый ответ: ".repeat(1 + frame % 4);
    p.extend([Prim::Clip(Some(RectF::new(80.0 + (frame % 5) as f32 * 7.0, 90.0, 300.0, 80.0))),
        Prim::Opacity(0.2 + (frame % 8) as f32 * 0.1),
        Prim::TextEffect { blur: if fog { 9.0 - (frame % 20) as f32 * 0.4 } else { 0.0 } },
        text(&run, 30.0, 100.0), Prim::TextEffect { blur: 0.0 }, Prim::Opacity(1.0), Prim::Clip(None)]);
    p
}

#[test]
fn old_text_survives_growing_clipped_runs_and_triple_buffer_damage() {
    let Some(mut renderer) = renderer() else { eprintln!("skipped: no software EGL"); return };
    let mut canvas = Canvas::new(&mut renderer, "Inter", "JetBrains Mono").unwrap();
    let size: Size<i32, Buffer> = (420, 180).into();
    let mut buffers: Vec<GlesTexture> = (0..3).map(|_| renderer.create_buffer(Fourcc::Abgr8888, size).unwrap()).collect();
    let mut reference: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size).unwrap();
    let mut tracker = OutputDamageTracker::new((420, 180), 1.0, Transform::Flipped180);
    let mut stable_ink = Vec::new();
    for frame in 0..60 {
        let mut elements: Vec<Element> = Vec::new();
        let clips = canvas.draw(&mut renderer, &prims(frame, (20..50).contains(&frame)), 1.0, &mut elements, &mut |_, _, _, _| {});
        let mut clip = None;
        let mut marks = clips.iter().peekable();
        let mut clipped = Vec::new();
        for (i, element) in elements.into_iter().enumerate() {
            while let Some((_, c)) = marks.next_if(|(at, _)| *at <= i) { clip = *c; }
            match clip {
                None => clipped.push(element),
                Some(r) => clipped.extend(Scissor::new(element,
                    Rectangle::new((r.x as i32, r.y as i32).into(), (r.w as i32, r.h as i32).into()), 1.0.into()).map(Element::from)),
            }
        }
        clipped.reverse();
        let partial = {
            let mut fb = renderer.bind(&mut buffers[frame % 3]).unwrap();
            tracker.render_output(&mut renderer, &mut fb, if frame < 3 { 0 } else { 3 }, &clipped, [0.0f32; 4]).unwrap();
            let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).unwrap();
            renderer.map_texture(&mapping).unwrap().to_vec()
        };
        let full = {
            let mut fb = renderer.bind(&mut reference).unwrap();
            OutputDamageTracker::new((420, 180), 1.0, Transform::Flipped180)
                .render_output(&mut renderer, &mut fb, 0, &clipped, [0.0f32; 4]).unwrap();
            let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).unwrap();
            renderer.map_texture(&mapping).unwrap().to_vec()
        };
        if frame == 0 {
            // At the first pose the tail is only 20% opaque (all channels
            // above 180 on white). Dark ink past the status icon is exactly
            // the two old labels, regardless of framebuffer orientation.
            stable_ink = full.iter().enumerate().filter(|(i, c)| **c < 180 && (i / 4) % 420 >= 30)
                .map(|(i, c)| (i, *c)).collect::<Vec<_>>();
            assert!(stable_ink.len() > 100, "the static old text was actually drawn");
        }
        assert!(stable_ink.iter().all(|(i, c)| partial[*i] == *c), "old ink changed at frame {frame}");
        let differing = partial.iter().zip(&full).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "partial frame {frame} differs from full rendering");
        canvas.end_frame();
    }
}
