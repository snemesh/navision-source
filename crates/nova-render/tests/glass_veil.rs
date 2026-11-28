// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Glass whose veil changes tells the damage tracker (#1705). A window's
//! frame takes its veil when the agent's spark stops running round it: the
//! blur is the same, only the finish's uniform changes. A buffer drawn by
//! damage — the flat layer under the windows — kept the glass without its
//! veil, and `NOVA_SCENE=compare` found `most=72` under the Помощник's
//! window once its turn ended.
use nova_anim::RectF;
use nova_render::{Backdrop, BackdropElement, BackdropStyle, PlateStyle};
use nova_theme::Color;
use smithay::{
    backend::{
        allocator::Fourcc,
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{
            damage::OutputDamageTracker,
            element::{solid::SolidColorRenderElement, Id, Kind},
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
            Bind, Color32F, ExportMem, Offscreen,
        },
    },
    utils::{Buffer, Rectangle, Size, Transform},
};

smithay::backend::renderer::element::render_elements! {
    Element<=GlesRenderer>;
    Glass=BackdropElement,
    Ground=SolidColorRenderElement,
}

const W: i32 = 240;
const H: i32 = 180;

fn renderer() -> Option<GlesRenderer> {
    let device = std::panic::catch_unwind(EGLDevice::enumerate).ok()?.ok()?.find(EGLDevice::is_software)?;
    // SAFETY: the display owns the device and the new context is not current elsewhere.
    let display = unsafe { EGLDisplay::new(device) }.ok()?;
    let context = EGLContext::new(&display).ok()?;
    unsafe { GlesRenderer::new(context) }.ok()
}

/// `elements` drawn by `tracker` into `buffer` (`age` 0: whole), read back.
fn draw(renderer: &mut GlesRenderer, tracker: &mut OutputDamageTracker, buffer: &mut GlesTexture, age: usize, elements: &[Element]) -> Vec<u8> {
    let mut fb = renderer.bind(buffer).unwrap();
    tracker.render_output(renderer, &mut fb, age, elements, [0.0f32; 4]).unwrap();
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size((W, H).into()), Fourcc::Abgr8888).unwrap();
    renderer.map_texture(&mapping).unwrap().to_vec()
}

/// Frames of a window's glass over a still ground, its veil coming once
/// the spark is gone, drawn by damage into one buffer as a flat layer is
/// and checked against each frame drawn whole. `finish`: from the third
/// frame on the pane is a finished picture of itself ([`Backdrop::finished`]),
/// as a pane that stood is.
fn veil_comes(finish: bool) {
    let Some(mut renderer) = renderer() else { eprintln!("skipped: no software EGL"); return };
    let mut backdrop = Backdrop::new(&mut renderer).unwrap();
    let ground = SolidColorRenderElement::new(Id::new(), Rectangle::from_size((W, H).into()), CommitCounter::default(), Color32F::new(0.3, 0.45, 0.9, 1.0), Kind::Unspecified);
    let rect = RectF::new(20.0, 20.0, 200.0, 140.0);
    let spark = BackdropStyle::frosted(12.0, 8.0, 1.4, Color::hex(0xf4f0fa));
    let mut plate = PlateStyle::fill(12.0, Color::hex(0xe8dcf6), Color::hex(0xe8dcf6));
    let calm = spark.veiled(&mut plate, 24.0);
    let size: Size<i32, Buffer> = (W, H).into();
    let mut layer: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size).unwrap();
    let mut whole: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size).unwrap();
    let mut tracker = OutputDamageTracker::new((W, H), 1.0, Transform::Normal);
    for (frame, style) in [spark, spark, spark, spark, calm, calm].iter().enumerate() {
        let glass = match finish && frame >= 2 {
            false => backdrop.element(&mut renderer, [&ground], "w1-frame-backdrop", rect, style, 1.0),
            true => backdrop.finished(&mut renderer, "w1-frame-backdrop", rect, style, 1.0),
        };
        let elements = [Element::Glass(glass.expect("the glass is drawn")), Element::Ground(ground.clone())];
        let by_damage = draw(&mut renderer, &mut tracker, &mut layer, usize::from(frame > 0), &elements);
        let fresh = draw(&mut renderer, &mut OutputDamageTracker::new((W, H), 1.0, Transform::Normal), &mut whole, 0, &elements);
        let most = by_damage.iter().zip(&fresh).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(most <= 1, "frame {frame} (finished: {finish}) drawn by damage differs from it drawn whole by {most}");
        backdrop.end_frame();
    }
}

#[test]
fn a_veil_that_comes_is_drawn_where_glass_is_drawn_by_damage() {
    veil_comes(false);
}

#[test]
fn a_veil_that_comes_is_drawn_over_a_finished_pane_too() {
    veil_comes(true);
}
