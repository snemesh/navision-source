// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zwlr_screencopy_manager_v1, version 3: screenshots with grim,
//! recordings with wf-recorder and screen sharing in browsers through
//! xdg-desktop-portal-wlr and PipeWire. A frame shows the output or a part
//! of it, with the pointer or without, in a shm buffer or a dmabuf; the
//! drawing is [`crate::screen::capture`]'s. A `copy_with_damage` frame waits for a
//! change and tells what changed since the client's previous frame of the
//! same region and pointer setting.

use super::privilege::privileged;
use crate::{
    screen::capture::{self, Source},
    state::NovaState,
};
use nova_core::OutputId;
use smithay::{
    output::Output,
    reexports::{
        wayland_protocols_wlr::screencopy::v1::server::{
            zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
            zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
        },
        wayland_server::{
            backend::{ClientId, GlobalId},
            protocol::wl_shm,
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    utils::{Physical, Size},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

const VERSION: u32 = 3;

pub fn global(dh: &DisplayHandle) -> GlobalId {
    dh.create_global::<NovaState, ZwlrScreencopyManagerV1, _>(VERSION, ())
}

/// What a client's capture session is per: the region (x, y, w, h in
/// physical pixels, or none for the whole output) and whether the pointer
/// is drawn.
type SessionKey = (Option<(i32, i32, i32, i32)>, bool);

/// A client's manager: damage is counted per region (x, y, w, h in
/// physical pixels, or none for the whole output) and pointer setting.
#[derive(Default)]
pub struct ManagerData {
    sessions: Mutex<HashMap<SessionKey, capture::SessionId>>,
}

pub struct FrameData {
    /// What the frame shows; `None` when it cannot be captured (another
    /// compositor's output, a region off the screen), which the client
    /// was told with `failed`.
    setup: Option<Setup>,
    used: AtomicBool,
}

struct Setup {
    source: Source,
    size: Size<i32, Physical>,
    cursor: bool,
    session: capture::SessionId,
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<ZwlrScreencopyManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ManagerData::default());
    }

    fn can_view(client: Client, _: &()) -> bool {
        privileged(&client)
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ManagerData> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        data: &ManagerData,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, overlay_cursor, output, region) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput { frame, overlay_cursor, output } => (frame, overlay_cursor, output, None),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion { frame, overlay_cursor, output, x, y, width, height } => {
                (frame, overlay_cursor, output, Some((x, y, width, height)))
            }
            _ => return,
        };
        let cursor = overlay_cursor != 0;
        let ours = Output::from_resource(&output).and_then(|o| state.wm.head_of(&o).map(|h| h.id));
        let source = ours.and_then(|o| state.screencopy_source(o, region));
        let Some((source, size)) = source.and_then(|s| Some((s, state.capture_size(&s).ok()?))) else {
            let frame = data_init.init(frame, FrameData { setup: None, used: AtomicBool::new(false) });
            frame.failed();
            return;
        };
        let key = match source {
            Source::Output { region: Some(r), .. } => (Some((r.loc.x, r.loc.y, r.size.w, r.size.h)), cursor),
            _ => (None, cursor),
        };
        let session = *data.sessions.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_insert_with(|| state.capture.new_session());
        let frame = data_init.init(frame, FrameData { setup: Some(Setup { source, size, cursor, session }), used: AtomicBool::new(false) });
        let (w, h) = (size.w as u32, size.h as u32);
        frame.buffer(wl_shm::Format::Xrgb8888, w, h, w * 4);
        if frame.version() >= 3 {
            if let Some((fourcc, _)) = state.capture.dmabuf_formats().first() {
                frame.linux_dmabuf(*fourcc as u32, w, h);
            }
            frame.buffer_done();
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &ZwlrScreencopyManagerV1, data: &ManagerData) {
        for (_, id) in data.sessions.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            state.capture.end_session(id);
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, FrameData> for NovaState {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let (buffer, with_damage) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, false),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if data.used.swap(true, Ordering::Relaxed) {
            frame.post_error(zwlr_screencopy_frame_v1::Error::AlreadyUsed, "the frame was already copied");
            return;
        }
        let Some(setup) = &data.setup else {
            frame.failed();
            return;
        };
        let target = match state.capture.target(&buffer, setup.size) {
            Ok(target) => target,
            Err(why) => {
                frame.post_error(zwlr_screencopy_frame_v1::Error::InvalidBuffer, why);
                return;
            }
        };
        let reply = frame.clone();
        state.capture(capture::Request {
            source: setup.source,
            cursor: setup.cursor,
            pointer: None,
            wait_damage: with_damage,
            session: Some(setup.session),
            size: Some(setup.size),
            target,
            owner: Some(frame.id()),
            done: Box::new(move |_, result| match result {
                Ok(frame) => {
                    reply.flags(zwlr_screencopy_frame_v1::Flags::empty());
                    if with_damage {
                        for d in &frame.damage {
                            reply.damage(d.loc.x as u32, d.loc.y as u32, d.size.w as u32, d.size.h as u32);
                        }
                    }
                    let (hi, lo, nsec) = capture::time_parts(frame.time);
                    reply.ready(hi, lo, nsec);
                }
                Err(_) => reply.failed(),
            }),
        });
    }

    fn destroyed(state: &mut Self, _: ClientId, frame: &ZwlrScreencopyFrameV1, _: &FrameData) {
        state.capture.cancel(&frame.id());
    }
}

impl NovaState {
    /// The whole output, or a region in its logical pixels clipped to it;
    /// `None` when nothing of the region is on the output.
    fn screencopy_source(&self, output: OutputId, region: Option<(i32, i32, i32, i32)>) -> Option<Source> {
        let Some((x, y, w, h)) = region else { return Some(Source::Output { output, region: None }) };
        let (size, scale) = self.capture_output(output).ok()?;
        let region = capture::physical_region((x as f64, y as f64, w as f64, h as f64), scale, size)?;
        Some(Source::Output { output, region: Some(region) })
    }
}
