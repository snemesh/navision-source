// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer in a capture that asks for it: where the monitor shows it
//! now, or where a screenshot keeps it ([`Request::pointer`]: where it was
//! when the shortcut was pressed, not where the area's corner was let go).
//! A window's own picture shows it while it is over that picture.

use super::Request;
use crate::{
    render::{pointer_elements, Chrome, Framed, NovaElement, Pointed},
    state::NovaState,
};
use nova_core::OutputId;
use smithay::backend::renderer::gles::GlesRenderer;

/// The kept pointer for a capture of `output`; nothing unless the capture
/// asks for the pointer and keeps one (the live one comes with the frame).
pub fn kept(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, req: &Request, output: OutputId, scale: f64) -> Vec<NovaElement> {
    match (&req.pointer, req.cursor) {
        (Some(p), true) => {
            let s = state.wm.screen(output);
            pointer_elements(renderer, chrome, p, (s.x as f64, s.y as f64), scale)
        }
        _ => Vec::new(),
    }
}

/// The frame's own pointer goes in: asked for, none kept, and shown.
pub fn live(req: &Request, state: &NovaState) -> bool {
    req.cursor && req.pointer.is_none() && state.input.show_cursor()
}

/// The pointer on a window's own picture `f`, when it is over it.
pub fn on_framed(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, req: &Request, f: &Framed, scale: f64) -> Vec<NovaElement> {
    let p = match &req.pointer {
        _ if !req.cursor => return Vec::new(),
        Some(p) => p.clone(),
        None if live(req, state) => Pointed::now(state),
        None => return Vec::new(),
    };
    if !f.shows(p.pos.x, p.pos.y) {
        return Vec::new();
    }
    pointer_elements(renderer, chrome, &p, f.origin, scale)
}
