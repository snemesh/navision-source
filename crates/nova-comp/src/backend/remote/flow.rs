// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A surface's commit on its way to the daemon: noticed ([`committed`]),
//! copied on the worker ([`begin`], [`copied`]) and forgotten when the
//! surface goes ([`gone`]), as the rules of [`super::windows`] say. Works on
//! the surfaces themselves and the remote side's state; what needs the
//! compositor (frame callbacks) the adapter does when told.

use super::{copy::Job, tree, Ctx};
use nova_remote_protocol::surface::{Rect, SurfaceId};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::compositor,
};

/// `surfaces` of a window, each with its name, after a commit somewhere in
/// its tree (`D`: the compositor's state, as its destruction hooks get it):
/// each that changed since its last copy is copied if the rules let it; one
/// that shows nothing the server can read is gone. Every
/// surface of the tree is looked at, since a subsurface's commit lands
/// with its parent's.
pub(super) fn committed<D: 'static>(ctx: &Ctx, surfaces: &[(WlSurface, SurfaceId)]) {
    for (surface, id) in surfaces {
        let id = *id;
        if tree::buffer_shape(surface).is_none() {
            gone(ctx, id);
            continue;
        }
        let commit = with_renderer_surface_state(surface, |s| s.current_commit());
        let start = {
            let mut remote = ctx.remote.borrow_mut();
            if commit.is_some() && remote.windows.since(id) == commit {
                continue;
            }
            let gone = remote.gone.clone();
            if let std::collections::hash_map::Entry::Vacant(seen) = remote.surfaces.entry(id) {
                seen.insert(surface.clone());
                compositor::add_destruction_hook(surface, move |_: &mut D, _| {
                    let _ = gone.send(id);
                });
            }
            remote.windows.committed(id)
        };
        if start {
            begin(ctx, id);
        }
    }
}

/// Copy surface `id`'s current buffer now, if the rules let it.
pub(super) fn begin(ctx: &Ctx, id: SurfaceId) {
    let Some(surface) = ctx.remote.borrow().surfaces.get(&id).cloned() else { return };
    let Some(shape) = tree::buffer_shape(&surface) else { return };
    let since = ctx.remote.borrow().windows.since(id);
    let taken = with_renderer_surface_state(&surface, |s| {
        let damage: Vec<Rect> = s
            .damage_since(since)
            .iter()
            .filter_map(|r| {
                // Damage reaching left of or above the buffer is cut there
                // (the copier cuts the rest).
                let (x0, y0) = (r.loc.x.max(0), r.loc.y.max(0));
                let (x1, y1) = (r.loc.x.saturating_add(r.size.w), r.loc.y.saturating_add(r.size.h));
                (x1 > x0 && y1 > y0).then(|| Rect::new(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
            })
            .collect();
        s.buffer().cloned().map(|b| (b, damage, s.current_commit()))
    })
    .flatten();
    let Some((buffer, damage, commit)) = taken else { return };
    let mut out = Vec::new();
    let mut remote = ctx.remote.borrow_mut();
    let copy = match remote.windows.begin(id, shape, commit, &mut out) {
        Ok(Some(copy)) => copy,
        Ok(None) => return,
        Err(err) => {
            tracing::warn!(?id, %err, "remote: no shared memory for a surface");
            return;
        }
    };
    let done = remote.copied.clone();
    let sent = remote.copier.send(Job { copy, buffer, damage }, &done);
    drop(remote);
    for (msg, fd) in out {
        ctx.send(&msg, fd);
    }
    if let Err(job) = sent {
        // No thread to copy on: the surface is not held for a copy never made.
        let job = *job;
        let none = ctx.remote.borrow_mut().windows.copied(id, job.copy.serial, job.copy.mirror, None);
        debug_assert!(none.is_none());
    }
}

/// A copy is back: the daemon hears the commit, the client's buffer goes
/// back to it (dropped here, on the main thread). The surface to let draw
/// again, when the copy failed and nothing will be presented. A copy late
/// for the window's scene is not sent: a pixel commit that waited for it
/// is copied now, with no `Read` to wait for.
pub(super) fn copied(ctx: &Ctx, done: super::copy::Copied) -> Option<SurfaceId> {
    let super::copy::Copied { copy, buffer, damage } = done;
    let failed = damage.is_none();
    let commit = ctx.remote.borrow_mut().windows.copied(copy.id, copy.serial, copy.mirror, damage);
    drop(buffer);
    match commit {
        Some(msg) => {
            ctx.send(&msg, None);
            None
        }
        None if failed => Some(copy.id),
        None => {
            begin(ctx, copy.id);
            None
        }
    }
}

/// Surface `id` is destroyed or shows nothing: the daemon hears it.
pub(super) fn gone(ctx: &Ctx, id: SurfaceId) {
    let gone = {
        let mut remote = ctx.remote.borrow_mut();
        remote.surfaces.remove(&id);
        remote.windows.gone(id)
    };
    if let Some(msg) = gone {
        ctx.send(&msg, None);
    }
}
