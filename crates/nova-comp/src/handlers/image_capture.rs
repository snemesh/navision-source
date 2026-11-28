// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ext-image-copy-capture-v1 with ext-image-capture-source-v1, the
//! standard successor of wlr-screencopy that current portals use. A
//! source is the output (ext_output_image_capture_source_manager_v1) or a
//! window (ext_foreign_toplevel_image_capture_source_manager_v1, from an
//! ext-foreign-toplevel-list handle); a session copies frames of it into
//! the client's buffers — the first one right away, each later one once
//! something changed, with what changed. The drawing is
//! [`crate::screen::capture`]'s.
//!
//! Cursor sessions (the pointer as a separate image) are not offered: a
//! cursor session's capture session stops at once, and clients draw the
//! pointer into frames with `paint_cursors` instead.

use super::privilege::privileged;
use crate::{
    screen::capture::{self, Failure, Source, SHM_FORMATS},
    state::NovaState,
};
use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::{
            image_capture_source::v1::server::{
                ext_foreign_toplevel_image_capture_source_manager_v1::{self as toplevel_sources, ExtForeignToplevelImageCaptureSourceManagerV1},
                ext_image_capture_source_v1::{self as source, ExtImageCaptureSourceV1},
                ext_output_image_capture_source_manager_v1::{self as output_sources, ExtOutputImageCaptureSourceManagerV1},
            },
            image_copy_capture::v1::server::{
                ext_image_copy_capture_cursor_session_v1::{self as cursor_session, ExtImageCopyCaptureCursorSessionV1},
                ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1},
                ext_image_copy_capture_manager_v1::{self as manager, ExtImageCopyCaptureManagerV1},
                ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
            },
        },
        wayland_server::{
            backend::{ClientId, GlobalId},
            protocol::{wl_buffer::WlBuffer, wl_output},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
        },
    },
    utils::{Physical, Rectangle, Size},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub fn globals(dh: &DisplayHandle) -> [GlobalId; 3] {
    [
        dh.create_global::<NovaState, ExtOutputImageCaptureSourceManagerV1, _>(1, ()),
        dh.create_global::<NovaState, ExtForeignToplevelImageCaptureSourceManagerV1, _>(1, ()),
        dh.create_global::<NovaState, ExtImageCopyCaptureManagerV1, _>(1, ()),
    ]
}

/// What a capture source stands for; `None` when it cannot be captured
/// (another compositor's output, a handle without a window).
pub struct SourceData(Option<Source>);

/// A capture session, shared with its frames.
pub struct SessionData(Arc<Shared>);

struct Shared {
    id: capture::SessionId,
    source: Option<Source>,
    cursor: bool,
    /// The size buffers must have, as the client was last told.
    size: Mutex<Size<i32, Physical>>,
    /// A frame object exists: there may be only one at a time.
    has_frame: AtomicBool,
    /// A frame was captured: later ones wait for a change.
    captured_once: AtomicBool,
    stopped: AtomicBool,
}

pub struct FrameData {
    shared: Arc<Shared>,
    session: ExtImageCopyCaptureSessionV1,
    state: Mutex<FrameState>,
}

#[derive(Default)]
struct FrameState {
    buffer: Option<WlBuffer>,
    captured: bool,
}

/// A cursor session: only whether its capture session was taken.
pub struct CursorSessionData(AtomicBool);

impl GlobalDispatch<ExtOutputImageCaptureSourceManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<ExtOutputImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        privileged(&client)
    }
}

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtOutputImageCaptureSourceManagerV1,
        request: output_sources::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let output_sources::Request::CreateSource { source, output } = request {
            let ours = Output::from_resource(&output).and_then(|o| state.wm.head_of(&o).map(|h| h.id));
            data_init.init(source, SourceData(ours.map(|output| Source::Output { output, region: None })));
        }
    }
}

impl GlobalDispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<ExtForeignToplevelImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        privileged(&client)
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for NovaState {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: toplevel_sources::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let toplevel_sources::Request::CreateSource { source, toplevel_handle } = request {
            data_init.init(source, SourceData(capture::toplevel_window(&toplevel_handle).map(Source::Window)));
        }
    }
}

impl Dispatch<ExtImageCaptureSourceV1, SourceData> for NovaState {
    fn request(_: &mut Self, _: &Client, _: &ExtImageCaptureSourceV1, _: source::Request, _: &SourceData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}

impl GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<ExtImageCopyCaptureManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        privileged(&client)
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        manager: &ExtImageCopyCaptureManagerV1,
        request: manager::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            manager::Request::CreateSession { session, source, options } => {
                let cursor = match options {
                    WEnum::Value(options) => options.contains(manager::Options::PaintCursors),
                    WEnum::Unknown(_) => {
                        data_init.init(session, state.session_data(None, false));
                        manager.post_error(manager::Error::InvalidOption, "unknown capture options");
                        return;
                    }
                };
                let source = source.data::<SourceData>().and_then(|d| d.0);
                let data = state.session_data(source, cursor);
                let shared = data.0.clone();
                let session = data_init.init(session, data);
                match source.map(|s| state.capture_size(&s)) {
                    Some(Ok(size)) => {
                        *shared.size.lock().unwrap_or_else(|e| e.into_inner()) = size;
                        state.send_constraints(&session, size);
                    }
                    _ => {
                        shared.stopped.store(true, Ordering::Relaxed);
                        session.stopped();
                    }
                }
            }
            manager::Request::CreatePointerCursorSession { session, .. } => {
                data_init.init(session, CursorSessionData(AtomicBool::new(false)));
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, CursorSessionData> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        cursor: &ExtImageCopyCaptureCursorSessionV1,
        request: cursor_session::Request,
        data: &CursorSessionData,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let cursor_session::Request::GetCaptureSession { session } = request {
            let session = data_init.init(session, state.session_data(None, false));
            if data.0.swap(true, Ordering::Relaxed) {
                cursor.post_error(cursor_session::Error::DuplicateSession, "the capture session was already taken");
                return;
            }
            session.stopped();
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, SessionData> for NovaState {
    fn request(
        _: &mut Self,
        _: &Client,
        session: &ExtImageCopyCaptureSessionV1,
        request: session::Request,
        data: &SessionData,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let session::Request::CreateFrame { frame } = request {
            data_init.init(frame, FrameData { shared: data.0.clone(), session: session.clone(), state: Mutex::default() });
            if data.0.has_frame.swap(true, Ordering::Relaxed) {
                session.post_error(session::Error::DuplicateFrame, "the session already has a frame");
            }
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &ExtImageCopyCaptureSessionV1, data: &SessionData) {
        state.capture.end_session(data.0.id);
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ExtImageCopyCaptureFrameV1,
        request: frame::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut fs = data.state.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(request, frame::Request::Destroy) && fs.captured {
            frame.post_error(frame::Error::AlreadyCaptured, "the frame was already captured");
            return;
        }
        match request {
            frame::Request::AttachBuffer { buffer } => fs.buffer = Some(buffer),
            frame::Request::DamageBuffer { x, y, width, height } => {
                // Frames are written whole, so the client's damage only needs to be valid.
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    frame.post_error(frame::Error::InvalidBufferDamage, "invalid buffer damage");
                }
            }
            frame::Request::Capture => {
                let Some(buffer) = fs.buffer.clone() else {
                    frame.post_error(frame::Error::NoBuffer, "capture without a buffer");
                    return;
                };
                fs.captured = true;
                drop(fs);
                state.capture_frame(frame, data, &buffer);
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, frame: &ExtImageCopyCaptureFrameV1, data: &FrameData) {
        data.shared.has_frame.store(false, Ordering::Relaxed);
        state.capture.cancel(&frame.id());
    }
}

impl NovaState {
    fn session_data(&mut self, source: Option<Source>, cursor: bool) -> SessionData {
        SessionData(Arc::new(Shared {
            id: self.capture.new_session(),
            source,
            cursor,
            size: Mutex::new(Size::from((0, 0))),
            has_frame: AtomicBool::new(false),
            captured_once: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        }))
    }

    /// What buffers the session takes: its size, then every shm and
    /// dmabuf format a capture writes.
    fn send_constraints(&self, session: &ExtImageCopyCaptureSessionV1, size: Size<i32, Physical>) {
        session.buffer_size(size.w as u32, size.h as u32);
        for format in SHM_FORMATS {
            session.shm_format(format);
        }
        let formats = self.capture.dmabuf_formats();
        if let (Some(device), false) = (self.capture.dmabuf_device(), formats.is_empty()) {
            session.dmabuf_device(device.to_ne_bytes().to_vec());
            for (code, modifiers) in formats {
                session.dmabuf_format(code as u32, modifiers.iter().flat_map(|m| m.to_ne_bytes()).collect());
            }
        }
        session.done();
    }

    fn capture_frame(&mut self, frame: &ExtImageCopyCaptureFrameV1, data: &FrameData, buffer: &WlBuffer) {
        let shared = data.shared.clone();
        let source = match shared.source {
            Some(source) if !shared.stopped.load(Ordering::Relaxed) => source,
            _ => {
                frame.failed(frame::FailureReason::Stopped);
                return;
            }
        };
        let size = *shared.size.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(target) = self.capture.target(buffer, size) else {
            frame.failed(frame::FailureReason::BufferConstraints);
            return;
        };
        let first = !shared.captured_once.load(Ordering::Relaxed);
        let (reply, session) = (frame.clone(), data.session.clone());
        self.capture(capture::Request {
            source,
            cursor: shared.cursor,
            pointer: None,
            wait_damage: !first,
            session: Some(shared.id),
            size: Some(size),
            target,
            owner: Some(frame.id()),
            done: Box::new(move |state, result| match result {
                Ok(captured) => {
                    shared.captured_once.store(true, Ordering::Relaxed);
                    reply.transform(wl_output::Transform::Normal);
                    // A session's first frame carries full damage, whatever came before.
                    let whole = [Rectangle::from_size(captured.size)];
                    let damage = if first { &whole[..] } else { &captured.damage[..] };
                    for d in damage {
                        reply.damage(d.loc.x, d.loc.y, d.size.w, d.size.h);
                    }
                    let (hi, lo, nsec) = capture::time_parts(captured.time);
                    reply.presentation_time(hi, lo, nsec);
                    reply.ready();
                }
                Err(Failure::Constraints) => {
                    // The source changed size: the client hears the new constraints first.
                    if let Ok(size) = state.capture_size(&source) {
                        *shared.size.lock().unwrap_or_else(|e| e.into_inner()) = size;
                        state.send_constraints(&session, size);
                    }
                    reply.failed(frame::FailureReason::BufferConstraints);
                }
                Err(Failure::Stopped) => {
                    if !shared.stopped.swap(true, Ordering::Relaxed) {
                        session.stopped();
                    }
                    reply.failed(frame::FailureReason::Stopped);
                }
                Err(Failure::Unknown) => reply.failed(frame::FailureReason::Unknown),
            }),
        });
    }
}
