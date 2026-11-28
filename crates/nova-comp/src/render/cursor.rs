// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer on an output: a client's own cursor surface, or the one of
//! NovaOS's pointers that stands for a cursor named by a client
//! (wp_cursor_shape_v1) or by the shell: resize arrows by direction, the
//! arrow for every other name. Screenshots draw it where it was when their
//! shortcut was pressed ([`Pointed`]).
//!
//! The pointer is one element of kind `Cursor`, topmost, in ARGB8888 at
//! one buffer pixel per screen pixel and on a whole pixel: what Smithay's
//! `DrmCompositor` needs to put it on the DRM cursor plane, where moving
//! it redraws nothing ([`client`] makes a client's cursor so, [`plane`]
//! tells `NOVA_PROFILE` why one stayed off). The drag icon is an ordinary
//! element under it, drawn into the picture; the agent's halo is one bitmap
//! with NovaOS's own pointers, in the plane, and plates in the picture under
//! a client's cursor ([`crate::agent::hands::halo`]).

mod client;
pub mod plane;

pub use client::ClientCursor;

use super::{Chrome, NovaElement};
use crate::state::NovaState;
use nova_core::OutputId;
use nova_render::{full_src, Pointer, CURSOR_SIZE};
use smithay::{
    backend::renderer::{
        element::{memory::MemoryRenderBufferRenderElement, surface::render_elements_from_surface_tree, Kind},
        gles::GlesRenderer,
    },
    input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData},
    reexports::wayland_server::Resource,
    utils::{Logical, Point, Scale},
    wayland::compositor::with_states,
};

/// The pointer as it stands: where on the desktop (logical px) and what it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Pointed {
    pub pos: Point<f64, Logical>,
    pub image: CursorImageStatus,
    /// Picking an area for a screenshot: a crosshair stands for a named cursor.
    pub crosshair: bool,
}

impl Pointed {
    pub fn now(state: &NovaState) -> Self {
        let image = match state.input.cursor_status() {
            // A client destroyed the surface of its pointer without naming
            // another: the arrow, not nothing.
            CursorImageStatus::Surface(surface) if !surface.is_alive() => CursorImageStatus::default_named(),
            image => image.clone(),
        };
        Self { pos: state.input.pointer_pos(), image, crosshair: state.shot_crosshair() }
    }
}

/// Pointer on `output`, with the agent's halo under it while the agent
/// drives ([`crate::agent::hands::halo`]). First element = topmost.
pub fn cursor_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> Vec<NovaElement> {
    cursor_elements_at(renderer, chrome, state, output, scale, None)
}

/// [`cursor_elements`] with the pointer drawn at `at` (desktop px) instead
/// of where it is: a frame that leaves the cursor plane where it stands
/// while the plane is moved outside the frames (`backend/udev/cursor_move.rs`).
pub fn cursor_elements_at(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64, at: Option<Point<f64, Logical>>) -> Vec<NovaElement> {
    let screen = state.wm.screen(output);
    let mut pointed = Pointed::now(state);
    pointed.pos = at.unwrap_or(pointed.pos);
    let origin = (screen.x as f64, screen.y as f64);
    let mut elements = match crate::agent::hands::halo::pointer_in_halo(renderer, chrome, state, &pointed, origin, scale) {
        Some(halo) => vec![halo],
        None => pointer_elements(renderer, chrome, &pointed, origin, scale),
    };
    // A Wayland app's drag icon, under the pointer.
    if let Some(icon) = state.input.dnd_icon() {
        let at = state.input.pointer_pos() - Point::<f64, Logical>::from((screen.x as f64, screen.y as f64));
        elements.extend(icon.elements(renderer, at, scale));
    }
    elements.extend(crate::agent::hands::halo::elements(renderer, chrome, state, output, scale));
    elements
}

/// `p` in a picture whose top left is at `origin` on the desktop. First
/// element = topmost.
pub fn pointer_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, p: &Pointed, origin: (f64, f64), scale: f64) -> Vec<NovaElement> {
    let pos = p.pos - Point::<f64, Logical>::from(origin);
    // Picking an area for a screenshot: the crosshair, whatever cursor a
    // window last set (one that hid it or drew its own must not leave the
    // picker without one).
    if p.crosshair {
        return named(renderer, chrome, Pointer::Crosshair, pos, scale);
    }
    match &p.image {
        CursorImageStatus::Hidden => Vec::new(),
        CursorImageStatus::Surface(surface) => {
            let hotspot = with_states(surface, |s| {
                s.data_map.get::<CursorImageSurfaceData>().map(|d| d.lock().unwrap().hotspot).unwrap_or_default()
            });
            let loc = (pos - hotspot.to_f64()).to_physical(scale).to_i32_round();
            // Ready for the cursor plane when it can be; else drawn as the
            // surface it is, into the picture.
            if let Some((buf, size)) = chrome.client_cursor.buffer(surface, scale) {
                let px = client::shown_px(size, scale);
                if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc.to_f64(), &buf, None, Some(full_src(px)), Some(size), Kind::Cursor) {
                    return vec![e.into()];
                }
            }
            render_elements_from_surface_tree(renderer, surface, loc, Scale::from(scale), 1.0, Kind::Cursor)
        }
        CursorImageStatus::Named(icon) => named(renderer, chrome, drawn(*icon), pos, scale),
    }
}

/// One of NovaOS's own pointers with its hotspot at `pos` (logical px on the output).
fn named(renderer: &mut GlesRenderer, chrome: &mut Chrome, pointer: Pointer, pos: Point<f64, Logical>, scale: f64) -> Vec<NovaElement> {
    let buf = chrome.icons.pointer(pointer, scale);
    let (hx, hy) = pointer.hotspot();
    // On a whole pixel, as the cursor plane is: the element then covers
    // exactly the buffer's pixels at any scale, and the plane takes them
    // unscaled.
    let at = Point::<f64, Logical>::from((pos.x - hx as f64, pos.y - hy as f64)).to_physical(scale).to_i32_round::<i32>().to_f64();
    let s = CURSOR_SIZE.round() as i32;
    let px = (CURSOR_SIZE * scale as f32).round().max(1.0) as i32;
    MemoryRenderBufferRenderElement::from_buffer(renderer, at, &buf, None, Some(full_src((px, px))), Some((s, s).into()), Kind::Cursor)
        .map(|e| vec![e.into()])
        .unwrap_or_default()
}

/// NovaOS's picture for a named cursor: by its CSS name, as a Remote
/// Navision client draws the agent's pointer from the name it is sent
/// (`Cursor::Named`).
pub(crate) fn drawn(icon: CursorIcon) -> Pointer {
    Pointer::named(icon.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_edge_named_by_a_client_gets_its_resize_arrow() {
        // Chromium and GTK name the edge they are resized from.
        assert_eq!(drawn(CursorIcon::SeResize), Pointer::ResizeNwse);
        assert_eq!(drawn(CursorIcon::NwResize), Pointer::ResizeNwse);
        assert_eq!(drawn(CursorIcon::NeResize), Pointer::ResizeNesw);
        assert_eq!(drawn(CursorIcon::SwResize), Pointer::ResizeNesw);
        assert_eq!(drawn(CursorIcon::EResize), Pointer::ResizeEw);
        assert_eq!(drawn(CursorIcon::WResize), Pointer::ResizeEw);
        assert_eq!(drawn(CursorIcon::NResize), Pointer::ResizeNs);
        assert_eq!(drawn(CursorIcon::SResize), Pointer::ResizeNs);
        assert_eq!(drawn(CursorIcon::Default), Pointer::Arrow);
        assert_eq!(drawn(CursorIcon::Text), Pointer::Arrow, "no picture of its own yet");
    }

    #[test]
    fn every_resize_and_the_crosshair_keep_their_picture() {
        use CursorIcon as C;
        for (icons, want) in [
            (&[C::EwResize, C::ColResize][..], Pointer::ResizeEw),
            (&[C::NsResize, C::RowResize], Pointer::ResizeNs),
            (&[C::NwseResize], Pointer::ResizeNwse),
            (&[C::NeswResize], Pointer::ResizeNesw),
            (&[C::Crosshair], Pointer::Crosshair),
            (&[C::Pointer, C::Wait, C::Grab], Pointer::Arrow),
        ] {
            for &icon in icons {
                assert_eq!(drawn(icon), want, "{icon:?}");
            }
        }
    }
}
