// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The video of a recording: every change of the screen, up to the
//! video's frame rate, drawn into a few GPU buffers of the recording's own
//! and encoded by `nova-recd` on the GPU's video engine
//! (`nova_record::video` is what the two say). The compositor only draws:
//! the buffers are passed to `nova-recd` once, as its descriptors, and
//! after that a frame is a line saying which buffer holds it and when it
//! was drawn. A buffer `nova-recd` has not given back is not drawn into,
//! and with none free a change waits for one: the main thread never
//! waits for the encoder.
//!
//! Buffers are linear XRGB8888 where the GPU draws into those: the video
//! engine imports them as they are, whatever the GPU's tiling.

use super::pace::{Gate, Stamp};
use crate::{
    screen::capture::{self, Captured, Failure, SessionId, Source, Target},
    state::NovaState,
};
use nova_child::{Link, Program, Protocol, Watch};
use nova_ipc::RecordedVideo;
use nova_record::video::{self, Buffer, Codec, Event, Request, Start};
use smithay::{
    backend::allocator::{
        dmabuf::{AsDmabuf, Dmabuf},
        gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        Allocator, Buffer as _, Fourcc, Modifier,
    },
    reexports::calloop::{
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, Mode, PostAction,
    },
};
use std::{
    fs::File,
    os::fd::AsRawFd,
    path::Path,
    time::{Duration, Instant},
};

/// Buffers a video draws into: one being drawn, one being encoded, two
/// waiting in the encoder.
const SLOTS: usize = 4;
const FORMAT: Fourcc = Fourcc::Xrgb8888;

/// How long `nova-recd` has to flush its encoder once told to stop: past
/// it the video ends as it is, so a stuck encoder never holds the summary.
/// The plain copy after that ([`Event::Plain`]) has none.
const FINISH: Duration = Duration::from_secs(15);

/// What a recording's video is asked to be.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSpec {
    pub fps: u32,
    /// Longest side; 0: the screen's own.
    pub max_size: u32,
    pub codec: Option<Codec>,
    /// Sound too, a second track.
    pub audio: Option<video::Audio>,
    /// The pointer is drawn in.
    pub cursor: bool,
}

/// `nova-recd`'s protocol, for the link.
pub struct Recd;

impl Protocol for Recd {
    type Message = Event;
    const SERVICE: &'static str = video::SERVICE;
    const TOPIC: &'static str = "recording";
    const VERSION: u32 = video::VERSION;
    const MAX_LINE: usize = 64 << 10;

    fn hello(message: &Event) -> Option<u32> {
        match message {
            Event::Hello { version } => Some(*version),
            _ => None,
        }
    }
}

struct Slot {
    dmabuf: Dmabuf,
    /// Being drawn, or with `nova-recd`.
    busy: bool,
}

pub struct Video {
    link: Link<Recd>,
    slots: Vec<Slot>,
    /// `nova-recd` set its encoder up.
    ready: bool,
    gate: Gate,
    session: SessionId,
    /// The buffer a capture waiting for a change draws into.
    queued: Option<usize>,
    result: RecordedVideo,
    /// No more frames: the file is being finished.
    ending: bool,
    /// The file is whole and `nova-recd` copies it into a plain one
    /// ([`Event::Plain`]): no deadline, it is waited for while it lives.
    plain: bool,
    /// The file is written (or none will be): `result` is all there is.
    pub done: bool,
    /// The pointer is drawn in.
    cursor: bool,
}

impl Video {
    /// A video that could not even start: why.
    pub fn failed(path: &Path, error: String) -> Self {
        tracing::warn!(%error, "recording: no video");
        let result = RecordedVideo { path: path.display().to_string(), error: Some(error), ..RecordedVideo::default() };
        Video { link: Link::new(Program::find(video::SERVICE), |_| false), slots: Vec::new(), ready: false, gate: Gate::new(1), session: 0, queued: None, result, ending: true, plain: false, done: true, cursor: true }
    }

    pub fn result(&self) -> RecordedVideo {
        self.result.clone()
    }

    /// When the loop must wake for the video: a change waiting out the
    /// frame rate's pause.
    pub fn wake_at(&self, stamp: &Stamp) -> Option<Instant> {
        (!self.ending).then(|| self.gate.wake_at(stamp)).flatten()
    }

    fn free(&self) -> Option<usize> {
        self.slots.iter().position(|s| !s.busy)
    }
}

impl NovaState {
    /// Start the video of recording `id`, which records `source` into the
    /// frames folder `dir`.
    pub(super) fn record_video_start(&mut self, id: u64, source: &Source, dir: &Path, spec: VideoSpec) -> Video {
        let path = dir.join(video::FILE);
        self.record_video_open(id, source, &path, spec).unwrap_or_else(|why| Video::failed(&path, why))
    }

    fn record_video_open(&mut self, id: u64, source: &Source, path: &Path, spec: VideoSpec) -> Result<Video, String> {
        let device = self.capture.dmabuf_device().ok_or("a video needs the GPU: this NovaOS draws in software")?;
        let modifiers = self.capture.dmabuf_formats().into_iter().find(|(code, _)| *code == FORMAT).map(|(_, m)| m).ok_or("the GPU draws into no XRGB8888 buffers")?;
        let size = self.capture_size(source).map_err(|f| format!("the screen to record: {f:?}"))?;
        let size = (size.w as u32, size.h as u32);
        let dmabufs = allocate(device, size, &modifiers)?;
        let out = video::out_size(size, spec.max_size);
        let codec = spec.codec.unwrap_or_else(|| Codec::auto(out.0, out.1));
        let buffers = dmabufs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let fd = d.handles().next().ok_or("a buffer without a plane")?;
                // SAFETY: lseek on a descriptor this borrows; a dmabuf's end is its size.
                let end = unsafe { libc::lseek(fd.as_raw_fd(), 0, libc::SEEK_END) };
                Ok(Buffer { fd: 3 + i as i32, size: end.max(0) as u64, offset: d.offsets().next().unwrap_or(0), stride: d.strides().next().unwrap_or(size.0 * 4) })
            })
            .collect::<Result<Vec<_>, &str>>()?;
        let handle = self.loop_handle.clone();
        let watch = move |w: Watch| {
            let generation = w.generation;
            handle
                .insert_source(Generic::new(w.lines, Interest::READ, Mode::Level), move |_, pipe, state| {
                    let keep = state.record_video_readable(id, generation, pipe);
                    Ok(if keep { PostAction::Continue } else { PostAction::Remove })
                })
                .map_err(|e| tracing::warn!(error = %e.error, "recording: cannot watch nova-recd"))
                .is_ok()
        };
        let mut link = Link::new(Program::find(video::SERVICE), watch);
        let fds: Vec<_> = dmabufs.iter().filter_map(|d| d.handles().next()).collect();
        link.start_passing(&fds).map_err(|e| format!("nova-recd did not start: {e:?}"))?;
        let modifier = dmabufs.first().map_or(0, |d| u64::from(d.format().modifier));
        let start = Start {
            device,
            width: size.0,
            height: size.1,
            fourcc: FORMAT as u32,
            modifier,
            buffers,
            path: path.display().to_string(),
            out_width: out.0,
            out_height: out.1,
            codec,
            fps: spec.fps,
            audio: spec.audio,
        };
        if !link.send(&Request::Start(start)) {
            return Err("nova-recd does not listen".into());
        }
        tracing::info!(id, ?codec, w = out.0, h = out.1, fps = spec.fps, "recording: video started");
        let result = RecordedVideo { path: path.display().to_string(), width: out.0, height: out.1, codec: format!("{codec:?}").to_lowercase(), audio: spec.audio.map(|a| a.name().into()), ..RecordedVideo::default() };
        Ok(Video {
            link,
            slots: dmabufs.into_iter().map(|dmabuf| Slot { dmabuf, busy: false }).collect(),
            ready: false,
            gate: Gate::new(spec.fps),
            session: self.capture.new_session(),
            queued: None,
            result,
            ending: false,
            plain: false,
            done: false,
            cursor: spec.cursor,
        })
    }

    /// Ask for the video frame of recording `id` that is due.
    pub(super) fn record_video_tick(&mut self, id: u64, now: Instant, stamp: Stamp) {
        let Some(rec) = self.record.live.get(&id) else { return };
        let (source, output, started) = (rec.source, rec.output, rec.frames + rec.dropped > 0);
        let Some(v) = self.record.live.get_mut(&id).and_then(|r| r.video.as_mut()).filter(|v| v.ready && !v.ending) else { return };
        // A capture waiting for a change its region never had gives way,
        // as the frames' does (`record_tick`).
        if v.gate.queued() && v.result.frames > 0 && self.capture.waiting(v.session) && !self.capture.kicked(output) {
            v.gate.unqueue();
            self.capture.withdraw(v.session);
            if let Some(slot) = v.queued.take() {
                v.slots[slot].busy = false;
            }
        }
        let Some(slot) = v.free() else { return };
        if !v.gate.poll(now, stamp) {
            return;
        }
        v.slots[slot].busy = true;
        v.queued = Some(slot);
        let wait_damage = v.result.frames > 0 || started;
        let (session, dmabuf, cursor) = (v.session, v.slots[slot].dmabuf.clone(), v.cursor);
        if wait_damage {
            self.capture.kick(output);
        }
        self.capture(capture::Request {
            source,
            cursor,
            pointer: None,
            wait_damage,
            session: Some(session),
            size: None,
            target: Target::Dmabuf(dmabuf),
            owner: None,
            done: Box::new(move |state, result| state.record_video_drawn(id, slot, result)),
        });
    }

    /// Buffer `slot` of recording `id`'s video was drawn (or not).
    fn record_video_drawn(&mut self, id: u64, slot: usize, result: Result<Captured, Failure>) {
        let Some(rec) = self.record.live.get_mut(&id) else { return };
        let clock = rec.clock;
        let Some(v) = rec.video.as_mut() else { return };
        v.gate.taken(Instant::now());
        v.queued = None;
        match result {
            Ok(c) if !v.ending => {
                let t = c.time.saturating_sub(clock).as_millis() as u64;
                if v.link.send(&Request::Frame { slot, t }) {
                    v.result.frames += 1;
                } else {
                    v.slots[slot].busy = false;
                    v.result.dropped += 1;
                }
            }
            Ok(_) => v.slots[slot].busy = false,
            Err(Failure::Constraints) => {
                // The screen changed size: the buffers no longer fit it.
                v.slots[slot].busy = false;
                self.record_video_stop(id, Some("the screen changed size".into()));
            }
            Err(why) => {
                tracing::debug!(id, ?why, "recording: a video frame failed, trying again with the next change");
                v.slots[slot].busy = false;
            }
        }
    }

    /// No more video frames for recording `id`: `nova-recd` finishes the
    /// file. `why`: it ends before the recording does.
    pub(super) fn record_video_stop(&mut self, id: u64, why: Option<String>) {
        let now = self.protocols.now();
        let Some(rec) = self.record.live.get_mut(&id) else { return };
        // The video lasts as long as the recording, its last frame shown till now.
        let t = now.saturating_sub(rec.clock).as_millis() as u64;
        let Some(v) = rec.video.as_mut().filter(|v| !v.ending) else { return };
        v.ending = true;
        if why.is_some() {
            v.result.error = why;
        }
        let session = v.session;
        if !v.link.send(&Request::End { t }) {
            v.link.stop(true);
            v.result.error.get_or_insert_with(|| "nova-recd stopped listening".into());
            v.done = true;
        }
        self.capture.withdraw(session);
        self.capture.end_session(session);
        let armed = self.loop_handle.insert_source(Timer::from_duration(FINISH), move |_, _, state| {
            state.record_video_overdue(id);
            TimeoutAction::Drop
        });
        if let Err(err) = armed {
            tracing::warn!(id, error = %err.error, "recording: cannot time the video's finish");
        }
    }

    /// `nova-recd` of recording `id` did not finish in time.
    fn record_video_overdue(&mut self, id: u64) {
        // Being made plain, it is a copy on the disk as long as the file:
        // waited for while nova-recd lives (its exit ends it as `lost`).
        let Some(v) = self.record.live.get_mut(&id).and_then(|r| r.video.as_mut()).filter(|v| !v.done && !v.plain) else { return };
        tracing::warn!(id, "recording: nova-recd did not finish the video in time");
        v.link.stop(true);
        v.result.error.get_or_insert_with(|| format!("nova-recd did not finish in {}s", FINISH.as_secs()));
        v.done = true;
        self.record_video_done(id);
    }

    /// `nova-recd` of recording `id` said something → keep reading it.
    fn record_video_readable(&mut self, id: u64, generation: u64, pipe: &File) -> bool {
        let Some(v) = self.record.live.get_mut(&id).and_then(|r| r.video.as_mut()) else { return false };
        let pump = v.link.readable(generation, pipe);
        for message in pump.messages {
            match message {
                Event::Hello { .. } => {}
                Event::Ready => v.ready = true,
                Event::Plain => {
                    tracing::info!(id, "recording: the video is whole, being made plain");
                    v.plain = true;
                }
                Event::Free { slot } => {
                    if let Some(s) = v.slots.get_mut(slot) {
                        s.busy = false;
                    }
                }
                Event::Done { frames, bytes, error, audio_error } => {
                    tracing::info!(id, frames, bytes, ?error, ?audio_error, "recording: video written");
                    if audio_error.is_some() {
                        v.result.audio_error = audio_error;
                    }
                    v.result.bytes = bytes;
                    v.result.frames = frames;
                    if error.is_some() {
                        v.result.error = error;
                    }
                    v.done = true;
                }
                Event::Failed { error } => {
                    tracing::warn!(id, %error, "recording: no video");
                    v.result.error = Some(error);
                    v.result.frames = 0;
                    v.done = true;
                }
            }
        }
        if pump.lost.is_some() && !v.done {
            v.result.error.get_or_insert_with(|| "nova-recd stopped".into());
            v.done = true;
        }
        let (keep, done) = (pump.keep, v.done);
        if done {
            let was_ending = std::mem::replace(&mut v.ending, true);
            let session = v.session;
            v.link.stop(false);
            if !was_ending {
                self.capture.withdraw(session);
                self.capture.end_session(session);
            }
            self.record_video_done(id);
        } else {
            self.record_tick(Instant::now());
        }
        keep && !done
    }
}

/// [`SLOTS`] linear buffers of `size` on the GPU `device` (a render
/// node's number), in a format the renderer draws into with `modifiers`.
fn allocate(device: u64, (w, h): (u32, u32), modifiers: &[u64]) -> Result<Vec<Dmabuf>, String> {
    let linear = u64::from(Modifier::Linear);
    if !modifiers.contains(&linear) {
        return Err("the GPU draws into no linear XRGB8888 buffers".into());
    }
    let node = video::render_node(device).ok_or_else(|| format!("no render node of device {device:#x}"))?;
    let file = std::fs::OpenOptions::new().read(true).write(true).open(&node).map_err(|e| format!("{}: {e}", node.display()))?;
    let gbm = GbmDevice::new(file).map_err(|e| format!("GBM on {}: {e}", node.display()))?;
    let mut allocator = GbmAllocator::new(gbm, GbmBufferFlags::RENDERING);
    (0..SLOTS)
        .map(|_| {
            let bo = allocator.create_buffer(w, h, FORMAT, &[Modifier::Linear]).map_err(|e| format!("a {w}×{h} video buffer: {e}"))?;
            let dmabuf = bo.export().map_err(|e| format!("exporting a video buffer: {e}"))?;
            if dmabuf.num_planes() != 1 {
                return Err(format!("a video buffer of {} planes", dmabuf.num_planes()));
            }
            Ok(dmabuf)
        })
        .collect()
}
