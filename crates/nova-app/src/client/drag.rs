// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window as a drag source: files dragged out to other apps or back
//! onto the window ([`crate::Cx::start_drag`]). The icon is drawn once
//! into memory and the compositor carries it with the pointer; the file
//! list goes out through the outbox when a drop asks for it.

use super::Client;
use crate::{
    drag::offer::{self, MIMES},
    DragFiles, DragOut,
};
use nova_outbox as outbox;
use smithay_client_toolkit::{
    data_device_manager::{data_source::DragSource, WritePipe},
    reexports::client::{
        protocol::{wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_shm, wl_surface::WlSurface},
        Proxy,
    },
    shm::slot::{Buffer, SlotPool},
};
use std::path::PathBuf;

/// A drag the window started, until it ends.
pub(super) struct Outgoing {
    source: DragSource,
    paths: Vec<PathBuf>,
    /// The icon's surface and the memory it shows, kept until the drag ends.
    icon: Option<(WlSurface, SlotPool, Buffer)>,
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        if let Some((surface, ..)) = &self.icon {
            surface.destroy();
        }
    }
}

impl Client {
    /// Start the app's drag from the press still held.
    pub(super) fn start_drag(&mut self, drag: DragFiles) {
        let (Some(manager), Some(device), Some(origin)) = (&self.data_manager, &self.data_device, self.surface().cloned()) else {
            tracing::warn!("no drag and drop");
            return;
        };
        if self.outgoing.is_some() || drag.paths.is_empty() {
            return;
        }
        // Copy only: whoever takes the files never deletes them here.
        let source = manager.create_drag_and_drop_source(&self.qh, MIMES, DndAction::Copy);
        let icon_surface = self.compositor.create_surface(&self.qh);
        source.start_drag(device, &origin, Some(&icon_surface), self.button_serial);
        let icon = match self.draw_icon(&icon_surface, &drag) {
            Ok(icon) => Some(icon),
            Err(err) => {
                tracing::warn!(%err, "the drag goes without its icon");
                None
            }
        };
        let icon = icon.map(|(pool, buffer)| (icon_surface.clone(), pool, buffer));
        if icon.is_none() {
            icon_surface.destroy();
        }
        self.outgoing = Some(Outgoing { source, paths: drag.paths, icon });
        self.call(|app, cx| app.drag_out(cx, DragOut::Started));
    }

    /// Draw the drag's icon into shared memory and show it on `surface`,
    /// held at the hotspot, at the window's scale rounded up.
    fn draw_icon(&mut self, surface: &WlSurface, drag: &DragFiles) -> Result<(SlotPool, Buffer), String> {
        let scale = self.scale().ceil().max(1.0) as i32;
        let gl = self.gl.as_mut().ok_or("the window is not drawn yet")?;
        let px = icon_px(drag.icon_size, scale);
        let rgba = gl.picture(&drag.icon, px, scale as f64).map_err(|e| e.to_string())?;
        let stride = px.0 * 4;
        let mut pool = SlotPool::new((stride * px.1) as usize, &self.shm).map_err(|e| format!("shared memory: {e}"))?;
        let (buffer, canvas) = pool.create_buffer(px.0, px.1, stride, wl_shm::Format::Argb8888).map_err(|e| format!("shared memory: {e}"))?;
        bgra_from_rgba(&rgba, canvas);
        let (dx, dy) = (-drag.hotspot.0.round() as i32, -drag.hotspot.1.round() as i32);
        surface.set_buffer_scale(scale);
        // wl_surface 5 moves a surface with `offset`, not with attach's x, y.
        if surface.version() >= 5 {
            surface.offset(dx, dy);
            buffer.attach_to(surface).map_err(|e| format!("{e:?}"))?;
        } else {
            surface.attach(Some(buffer.wl_buffer()), dx, dy);
        }
        surface.damage_buffer(0, 0, px.0, px.1);
        surface.commit();
        Ok((pool, buffer))
    }

    /// The window's own drag is over this window: [`super::dnd`] takes it
    /// as the app's, not as another app's files.
    pub(super) fn dragging_own(&self) -> bool {
        self.outgoing.is_some()
    }

    /// The own drag was let go over the window: done here, without reading.
    pub(super) fn own_drop(&mut self, pos: (f32, f32)) {
        self.outgoing = None;
        let mods = self.mods;
        self.call(|app, cx| app.drag_out(cx, DragOut::Here { pos, mods }));
    }

    /// The pointer's button came up as an ordinary release: the compositor
    /// never took the drag (the press was not the one it knows). The app
    /// hears the release as it would without a drag.
    pub(super) fn drag_refused(&mut self) {
        if self.outgoing.take().is_some() {
            tracing::warn!("the desktop did not take the drag");
        }
    }

    /// A drop asks for `mime`: the outbox writes the list, so a slow reader
    /// never holds up the window. The pipe comes back when `source` is not
    /// the drag's.
    pub(super) fn send_drag(&mut self, source: &WlDataSource, mime: &str, fd: WritePipe) -> Option<WritePipe> {
        let Some(out) = self.outgoing.as_ref().filter(|o| o.source.inner() == source) else { return Some(fd) };
        let (paths, mime) = (out.paths.clone(), mime.to_string());
        outbox::send(fd.into(), "drag", move || Ok(Box::new(offer::bytes(&paths, &mime)) as outbox::Bytes));
        None
    }

    /// The drag `source` ended: another app took it, or nothing did.
    pub(super) fn drag_ended(&mut self, source: &WlDataSource, taken: bool) {
        if self.outgoing.as_ref().is_some_and(|o| o.source.inner() == source) {
            self.outgoing = None;
            let out = if taken { DragOut::Taken } else { DragOut::Cancelled };
            self.call(|app, cx| app.drag_out(cx, out));
        }
    }
}

/// The icon's buffer at integer `scale`: whole pixels, at least one.
fn icon_px(size: (f32, f32), scale: i32) -> (i32, i32) {
    let side = |v: f32| ((v * scale as f32).ceil() as i32).max(1);
    (side(size.0), side(size.1))
}

/// RGBA (GL's read-back) into wl_shm's ARGB8888, which is BGRA in memory.
fn bgra_from_rgba(rgba: &[u8], out: &mut [u8]) {
    for (src, dst) in rgba.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
        *dst = [src[2], src[1], src[0], src[3]];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_whole_pixels_at_the_scale() {
        assert_eq!(icon_px((120.5, 36.0), 2), (241, 72));
        assert_eq!(icon_px((0.0, 0.2), 1), (1, 1));
    }

    #[test]
    fn red_and_blue_trade_places() {
        let mut out = [0u8; 8];
        bgra_from_rgba(&[10, 20, 30, 255, 1, 2, 3, 4], &mut out);
        assert_eq!(out, [30, 20, 10, 255, 3, 2, 1, 4]);
    }
}
