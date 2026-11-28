// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's surfaces as the client gets them: its root, its subsurfaces
//! (a browser's video) and its popups (menus, tooltips) with their own
//! subsurfaces, each a surface of its own on the wire, in the order the GL
//! path draws them (`Window::render_elements`: the root's tree bottom to
//! top, then each popup's) and where it puts them. The client draws them
//! all at the window's `Prim::Content`.
//!
//! A root surface is named by its window's id; every other surface gets a
//! name of its own the first time it is seen, kept on the surface, in a
//! range window ids never reach.

use super::windows::{surface_id, Shape};
use nova_core::WindowId;
use nova_remote_protocol::surface::SurfaceId;
use smithay::{
    backend::renderer::utils::{with_renderer_surface_state, RendererSurfaceStateUserData},
    desktop::{PopupManager, Window},
    reexports::wayland_server::protocol::{wl_shm, wl_surface::WlSurface},
    utils::{Logical, Point, Size},
    wayland::{
        compositor::{self, SurfaceData, TraversalAction},
        seat::WaylandFocus,
        shell::xdg::{XdgPopupSurfaceData, XDG_POPUP_ROLE},
        shm,
    },
};
use std::sync::atomic::{AtomicU64, Ordering};

/// Names of surfaces other than windows' roots start here: window ids
/// count up from 1 and never get near it.
const OTHERS: u64 = 1 << 62;
static NEXT: AtomicU64 = AtomicU64::new(OTHERS);

/// The name a surface has on the wire, kept on it.
struct Named(SurfaceId);

/// A surface of a window, where the GL path draws it.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub surface: WlSurface,
    /// From the root surface's origin, in logical points.
    pub at: Point<i32, Logical>,
    pub size: Size<i32, Logical>,
}

/// `window`'s surfaces that show something, bottom to top.
pub(super) fn parts(window: &Window) -> Vec<Part> {
    let Some(root) = window.wl_surface().map(|s| s.into_owned()) else { return Vec::new() };
    let mut parts = own(&root);
    parts.extend(popups(&root));
    parts
}

/// The surfaces of `root`'s own tree (it and its subsurfaces) that show
/// something, bottom to top, from `root`'s origin.
pub(super) fn own(root: &WlSurface) -> Vec<Part> {
    let mut parts = Vec::new();
    push_tree(root, (0, 0).into(), &mut parts);
    parts
}

/// The surfaces of `root`'s popups that show something, each popup's tree
/// bottom to top, from `root`'s origin.
pub(super) fn popups(root: &WlSurface) -> Vec<Part> {
    let mut parts = Vec::new();
    for (popup, offset) in PopupManager::popups_for_surface(root) {
        push_tree(popup.wl_surface(), offset - popup.geometry().loc, &mut parts);
    }
    parts
}

/// `surface` and its subsurfaces, bottom to top, as Smithay places them
/// (`render_elements_from_surface_tree`).
fn push_tree(surface: &WlSurface, at: Point<i32, Logical>, parts: &mut Vec<Part>) {
    // From the surface data the walk hands over: it holds each surface's
    // lock, and asking for the surface's state again would wait on it.
    let view = |states: &SurfaceData| states.data_map.get::<RendererSurfaceStateUserData>().and_then(|d| d.lock().ok()?.view());
    compositor::with_surface_tree_upward(
        surface,
        at,
        |_, states, at| match view(states) {
            Some(v) => TraversalAction::DoChildren(*at + v.offset),
            None => TraversalAction::SkipChildren,
        },
        |s, states, at| {
            if let Some(v) = view(states) {
                parts.push(Part { surface: s.clone(), at: *at + v.offset, size: v.dst });
            }
        },
        |_, _, _| true,
    );
}

/// The root surface of the tree `surface` is in: up through subsurfaces'
/// parents and popups' parents to a toplevel (or a layer surface, or one
/// with no role yet).
pub(super) fn root_of(surface: &WlSurface) -> WlSurface {
    let mut s = surface.clone();
    loop {
        if let Some(parent) = compositor::get_parent(&s) {
            s = parent;
            continue;
        }
        if compositor::get_role(&s) == Some(XDG_POPUP_ROLE) {
            let parent = compositor::with_states(&s, |states| states.data_map.get::<XdgPopupSurfaceData>().and_then(|d| d.lock().ok()?.parent.clone()));
            if let Some(parent) = parent {
                s = parent;
                continue;
            }
        }
        return s;
    }
}

/// The name of `surface` of `window`: the window's for its root, else its
/// own, given now if it has none.
pub(super) fn name(surface: &WlSurface, window: WindowId, root: bool) -> SurfaceId {
    if root {
        return surface_id(window);
    }
    own_name(surface)
}

/// `surface`'s own name, given now if it has none: a layer surface's, a
/// popup's, a subsurface's.
pub(super) fn own_name(surface: &WlSurface) -> SurfaceId {
    compositor::with_states(surface, |s| {
        s.data_map.insert_if_missing(|| Named(SurfaceId(NEXT.fetch_add(1, Ordering::Relaxed))));
        s.data_map.get::<Named>().map_or(SurfaceId(OTHERS), |n| n.0)
    })
}

/// The name `surface` was given, if any ([`name`]; a root's is its window's).
pub(super) fn named(surface: &WlSurface) -> Option<SurfaceId> {
    compositor::with_states(surface, |s| s.data_map.get::<Named>().map(|n| n.0))
}

/// Which root surface sent to the client `surface` is (a window's, or a
/// layer surface's), noted on it by [`note_root`]: found without the
/// compositor's state, which is borrowed while frame callbacks go out.
struct Root(SurfaceId);

pub(super) fn note_root(surface: &WlSurface, id: SurfaceId) {
    compositor::with_states(surface, |s| {
        s.data_map.insert_if_missing(|| Root(id));
    });
}

/// The name of the root surface `surface` is, if noted ([`note_root`]).
pub(super) fn root_name(surface: &WlSurface) -> Option<SurfaceId> {
    compositor::with_states(surface, |s| s.data_map.get::<Root>().map(|w| w.0))
}

/// Whether `surface` is in a layer surface's tree that went to the client
/// ([`note_root`] on a layer surface, whose name is no window's).
pub(super) fn in_layer(surface: &WlSurface) -> bool {
    root_name(&root_of(surface)).is_some_and(|id| !is_root(id))
}

/// Whether `id` names a window's root surface.
pub(super) fn is_root(id: SurfaceId) -> bool {
    id.0 < OTHERS
}

/// `surface`'s buffer as the client would get it, if it is one the server
/// can copy (`wl_shm`, ARGB or XRGB).
pub(super) fn buffer_shape(surface: &WlSurface) -> Option<Shape> {
    with_renderer_surface_state(surface, |s| {
        let buffer = s.buffer()?;
        let scale = f64::from(s.buffer_scale().max(1));
        shm::with_buffer_contents(buffer, |_, _, data| {
            let opaque = match data.format {
                wl_shm::Format::Argb8888 => false,
                wl_shm::Format::Xrgb8888 => true,
                _ => return None,
            };
            (data.width > 0 && data.height > 0).then_some(Shape { width: data.width as u32, height: data.height as u32, opaque, scale })
        })
        .ok()
        .flatten()
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_surfaces_are_named_apart_from_windows() {
        assert!(is_root(surface_id(WindowId(1))));
        assert!(is_root(surface_id(WindowId(1 << 40))));
        assert!(!is_root(SurfaceId(OTHERS)));
        assert!(!is_root(SurfaceId(NEXT.load(Ordering::Relaxed))));
    }
}
