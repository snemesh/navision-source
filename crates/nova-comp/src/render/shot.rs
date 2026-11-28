// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot overlay of an output as GPU elements: the shell's layout
//! of it ([`nova_shell_ui::build_shot`]), with the pictures only the
//! compositor has drawn into it — the thumbnail's and the loupe's. Its
//! glass shows the scene under it.

use super::{Chrome, NovaElement};
use crate::state::NovaState;
use nova_core::{OutputId, Rect};
use nova_render::full_src;
use nova_shell_ui::{Prim, ShellInput};
use smithay::{
    backend::renderer::{
        element::{memory::MemoryRenderBufferRenderElement, Kind},
        gles::GlesRenderer,
    },
    utils::{Logical, Point, Size},
};

/// The screenshot overlay of `output` (first = topmost) over `under`, the
/// scene's elements (first = topmost).
pub(super) fn shot_overlay(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64, under: &[NovaElement]) -> Vec<NovaElement> {
    let name = state.wm.head(output).map(|h| h.output.name()).unwrap_or_default();
    let Some(view) = state.shot_view(output, std::time::Instant::now(), &name) else {
        state.shot.drawn(output, None);
        return Vec::new();
    };
    let screen = state.wm.screen(output);
    let zone = state.wm.head(output).map_or(screen, |h| h.zone);
    let zone = Rect::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
    let mut input = ShellInput::bare((screen.w, screen.h), zone, state.shell.theme(), state.shell.mode(), state.settings.solid());
    input.blur = super::glass_blur(state);
    let scene = nova_shell_ui::build_shot(&input, &view, &mut chrome.canvas.text);
    let mut back: Vec<NovaElement> = Vec::new();
    let Chrome { canvas, glass, .. } = chrome;
    // The bar, its hints and the thumbnail's buttons are glass over the scene.
    let mut slot = |renderer: &mut GlesRenderer, _: &mut nova_render::Painter, prim: &Prim, back: &mut Vec<NovaElement>| {
        if let Prim::Backdrop { id, rect, style } = prim {
            let pane = glass.over(renderer, under, back, id, *rect, style, scale);
            back.extend(pane);
        }
    };
    canvas.draw(renderer, &scene.below, scale, &mut back, &mut slot);
    if let (Some(rect), Some(thumb)) = (scene.picture, state.shot.thumb()) {
        let at = Point::<f64, Logical>::from((rect.x as f64, rect.y as f64)).to_physical(scale);
        let size: Size<i32, Logical> = (rect.w.round() as i32, rect.h.round() as i32).into();
        let src = full_src((thumb.px.0 as i32, thumb.px.1 as i32));
        match MemoryRenderBufferRenderElement::from_buffer(renderer, at, &thumb.picture, None, Some(src), Some(size), Kind::Unspecified) {
            Ok(e) => back.push(e.into()),
            Err(err) => tracing::warn!(?err, "screenshot thumbnail upload failed"),
        }
    }
    canvas.draw(renderer, &scene.above, scale, &mut back, &mut slot);
    // The loupe over everything: its shadow, the magnified pixels, its rim and card.
    if let Some(rect) = scene.loupe {
        canvas.draw(renderer, &scene.under_loupe, scale, &mut back, &mut slot);
        back.extend(state.shot_loupe_element(renderer, output, rect, scale));
        canvas.draw(renderer, &scene.over_loupe, scale, &mut back, &mut slot);
    }
    state.shot.drawn(output, Some(scene.hits));
    back.reverse();
    back
}
