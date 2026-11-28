// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thumbnail dragged into an app, as on a Mac: into a chat, a
//! browser's upload, Files, a terminal. NovaOS is the drag's source: apps
//! get the file (`text/uri-list`), the picture (`image/png`) or the path
//! (`text/plain`), whichever they take; a drop sends the thumbnail away.

use crate::frame::clock::Redraw;
use super::*;
use smithay::{
    input::{pointer::GrabStartData, Seat},
    reexports::wayland_server::protocol::wl_data_device_manager::DndAction,
    utils::SERIAL_COUNTER,
    wayland::selection::data_device::{start_dnd, ServerDndGrabHandler, SourceMetadata},
};
use std::{os::fd::OwnedFd, path::Path};

/// How far (logical px) a press on the thumbnail moves before it is a drag.
pub(super) const DRAG_START: f64 = 6.0;

/// A drag of the thumbnail under way.
pub(super) struct Dragging {
    /// The file it carries.
    pub path: PathBuf,
    /// An app took it.
    pub dropped: bool,
}

impl NovaState {
    /// The press on the thumbnail moved far enough: a drag starts, with
    /// the pointer, and apps under it are offered the screenshot.
    pub(super) fn shot_drag_start(&mut self, pos: Point<f64, Logical>) {
        let Some(t) = &self.shot.thumb else { return };
        self.shot.thumb_press = None;
        self.shot.thumb_pressed = false;
        self.shot.dragging = Some(Dragging { path: t.path.clone(), dropped: false });
        let start = GrabStartData { focus: None, button: BTN_LEFT, location: pos };
        let metadata = SourceMetadata { mime_types: DRAG_MIMES.iter().map(|m| m.to_string()).collect(), dnd_action: DndAction::Copy };
        let (dh, seat) = (self.dh.clone(), self.seat.clone());
        start_dnd(&dh, &seat, self, SERIAL_COUNTER.next_serial(), Some(start), None, metadata);
        self.frame.redraw(Redraw::Shot);
    }

    /// The drag is over: dropped, the thumbnail goes; else it comes back.
    fn shot_drag_end(&mut self) {
        let Some(drag) = self.shot.dragging.take() else { return };
        if drag.dropped {
            self.shot_thumb_away();
        } else if let Some(t) = &mut self.shot.thumb {
            t.until = t.until.max(Instant::now() + THUMB_LINGER);
        }
        self.frame.redraw(Redraw::Shot);
    }
}

/// What a dragged screenshot offers, best first.
const DRAG_MIMES: [&str; 4] = ["text/uri-list", "image/png", "text/plain;charset=utf-8", "text/plain"];

/// The bytes a drop asks for, read off the main thread when it is the picture.
fn drag_data(path: &Path, mime: &str) -> std::io::Result<Vec<u8>> {
    Ok(match mime {
        "text/uri-list" => format!("{}\r\n", nova_paths::uri::file_uri(path)).into_bytes(),
        "image/png" => std::fs::read(path)?,
        _ => path.to_string_lossy().into_owned().into_bytes(),
    })
}

impl ServerDndGrabHandler for NovaState {
    fn send(&mut self, mime_type: String, fd: OwnedFd, _seat: Seat<Self>) {
        let Some(path) = self.shot.dragging.as_ref().map(|d| d.path.clone()) else { return };
        nova_outbox::send(fd, "screenshot drag", move || {
            drag_data(&path, &mime_type)
                .map(|bytes| Box::new(bytes) as nova_outbox::Bytes)
                .inspect_err(|err| tracing::warn!(%err, path = %path.display(), "screenshot drag: cannot read it"))
        });
    }

    fn dropped(&mut self, _seat: Seat<Self>) {
        if let Some(d) = &mut self.shot.dragging {
            d.dropped = true;
        }
    }

    fn cancelled(&mut self, _seat: Seat<Self>) {
        self.shot_drag_end();
    }

    fn finished(&mut self, _seat: Seat<Self>) {
        self.shot_drag_end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_screenshot_is_a_file_a_picture_or_a_path() {
        let dir = std::env::temp_dir().join(format!("nova-drag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Снимок экрана 1.png");
        std::fs::write(&path, b"PNG").unwrap();
        let uri = String::from_utf8(drag_data(&path, "text/uri-list").unwrap()).unwrap();
        assert!(uri.starts_with("file:///") && uri.ends_with("%D0%A1%D0%BD%D0%B8%D0%BC%D0%BE%D0%BA%20%D1%8D%D0%BA%D1%80%D0%B0%D0%BD%D0%B0%201.png\r\n"), "{uri}");
        assert_eq!(drag_data(&path, "image/png").unwrap(), b"PNG");
        assert_eq!(drag_data(&path, "text/plain").unwrap(), path.to_string_lossy().as_bytes());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
