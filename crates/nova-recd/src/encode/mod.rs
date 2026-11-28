// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The video encoder: the compositor's buffers in, an MP4 out, all of it
//! on the GPU through FFmpeg's VAAPI.
//!
//! A buffer comes in as a DRM PRIME frame — the dmabuf as it is, no pixel
//! touched by the processor — and goes through a filter graph that maps it
//! to a VAAPI surface and has the video processor scale it and turn it
//! into NV12 (`hwmap`, `scale_vaapi`); the encoder (`h264_vaapi`,
//! `hevc_vaapi`) takes that. Frames carry the time they were drawn: the
//! video has as many frames as the screen changed, at their real times.
//! The file is a fragmented MP4, playable up to its last fragment even if
//! this process is killed; once it is done, it is copied into a plain one
//! that QuickTime opens too ([`plain`]).
//!
//! A buffer is given back once a packet of its frame or a later one came
//! out of the encoder: by then the video processor has read it.

pub(crate) mod av;
mod mux;
mod params;
mod plain;

use crate::audio;
use av::{again, check, cstring, Buf, Frame, Packet};
use ffmpeg_sys_next as ff;
use mux::{Mux, Track};
use nova_record::video::{Codec, Start};
use std::{collections::VecDeque, ffi::c_int, ptr};

pub struct Encoder {
    start: Start,
    drm_frames: Buf,
    graph: *mut ff::AVFilterGraph,
    source: *mut ff::AVFilterContext,
    sink: *mut ff::AVFilterContext,
    /// Opened with the first filtered frame, which brings its surfaces.
    codec: Option<(*mut ff::AVCodecContext, Mux)>,
    /// Buffers in the encoder: the time of their frame and the slot.
    inflight: VecDeque<(i64, usize)>,
    last_pts: i64,
    /// The first frame's time: the video starts with it, not with the
    /// recording, whose first half second goes on setting the encoder up.
    first_t: Option<u64>,
    pub frames: u64,
    /// The first picture came out of the encoder.
    picture_out: bool,
    /// The sound, when asked for and it could start.
    sound: Option<audio::Track>,
    /// What went wrong with the sound asked for.
    pub sound_error: Option<String>,
    // Kept for the graph's and encoder's sake: freed last.
    _device: Buf,
}

// SAFETY: the encoder is used from one thread at a time (the service's).
unsafe impl Send for Encoder {}

impl Encoder {
    /// Set up for `start` on the GPU of its render node `node`.
    pub fn new(start: Start, node: &str) -> Result<Self, String> {
        let format = av::pixel_format(start.fourcc).ok_or_else(|| format!("buffers of fourcc {:#x} are not known", start.fourcc))?;
        let node = cstring(node)?;
        let mut device = ptr::null_mut();
        // SAFETY: FFmpeg's documented calls, each result checked; every
        // pointer handed over is live for the call.
        unsafe {
            // The buffers are DRM's; the filters derive VAAPI from it
            // (`hwmap`). FFmpeg derives no DRM device from a VAAPI one.
            check("opening the GPU (DRM)", ff::av_hwdevice_ctx_create(&mut device, ff::AVHWDeviceType::AV_HWDEVICE_TYPE_DRM, node.as_ptr(), ptr::null_mut(), 0))?;
            let drm = Buf(device);
            let drm_frames = Buf(ff::av_hwframe_ctx_alloc(drm.0));
            if drm_frames.0.is_null() {
                return Err("no memory for the frames context".into());
            }
            let ctx = (*drm_frames.0).data as *mut ff::AVHWFramesContext;
            (*ctx).format = ff::AVPixelFormat::AV_PIX_FMT_DRM_PRIME;
            (*ctx).sw_format = format;
            (*ctx).width = start.width as c_int;
            (*ctx).height = start.height as c_int;
            check("the frames context", ff::av_hwframe_ctx_init(drm_frames.0))?;
            let (graph, source, sink) = graph(&start, &drm_frames)?;
            let (sound, sound_error) = match start.audio.map(audio::Track::new) {
                None => (None, None),
                Some(Ok(t)) => (Some(t), None),
                Some(Err(e)) => {
                    tracing::warn!(error = %e, "no sound");
                    (None, Some(e))
                }
            };
            Ok(Self { start, drm_frames, graph, source, sink, codec: None, inflight: VecDeque::new(), last_pts: -1, first_t: None, frames: 0, picture_out: false, sound, sound_error, _device: drm })
        }
    }

    /// Encode buffer `slot`, drawn `t` ms in → the slots given back.
    pub fn push(&mut self, slot: usize, t: u64) -> Result<Vec<usize>, String> {
        let b = self.start.buffers.get(slot).ok_or_else(|| format!("no buffer {slot}"))?;
        // Times only go forward, even two frames in the same millisecond.
        if self.first_t.is_none() {
            if let Some(sound) = &mut self.sound {
                sound.begin();
            }
        }
        let first = *self.first_t.get_or_insert(t);
        let pts = (t.saturating_sub(first) as i64).max(self.last_pts + 1);
        self.last_pts = pts;
        let frame = Frame::new()?;
        // SAFETY: the descriptor is owned by the frame's buffer and freed
        // with it (`free_descriptor`); the fd stays this process's.
        unsafe {
            let mut desc: Box<ff::AVDRMFrameDescriptor> = Box::new(std::mem::zeroed());
            desc.nb_objects = 1;
            desc.objects[0].fd = b.fd;
            desc.objects[0].size = b.size as usize;
            desc.objects[0].format_modifier = self.start.modifier;
            desc.nb_layers = 1;
            desc.layers[0].format = self.start.fourcc;
            desc.layers[0].nb_planes = 1;
            desc.layers[0].planes[0].object_index = 0;
            desc.layers[0].planes[0].offset = b.offset as isize;
            desc.layers[0].planes[0].pitch = b.stride as isize;
            let raw = Box::into_raw(desc);
            let f = frame.0;
            (*f).buf[0] = ff::av_buffer_create(raw.cast(), std::mem::size_of::<ff::AVDRMFrameDescriptor>() as _, Some(free_descriptor), ptr::null_mut(), 0);
            if (*f).buf[0].is_null() {
                drop(Box::from_raw(raw));
                return Err("no memory for a frame's buffer".into());
            }
            (*f).data[0] = raw.cast();
            (*f).format = ff::AVPixelFormat::AV_PIX_FMT_DRM_PRIME as c_int;
            (*f).width = self.start.width as c_int;
            (*f).height = self.start.height as c_int;
            (*f).pts = pts;
            (*f).hw_frames_ctx = self.drm_frames.share();
            check("handing a frame to the filters", ff::av_buffersrc_add_frame_flags(self.source, f, 0))?;
        }
        self.inflight.push_back((pts, slot));
        self.frames += 1;
        self.pull()
    }

    /// Frames out of the filters into the encoder, packets out of it into
    /// the file → the slots given back.
    fn pull(&mut self) -> Result<Vec<usize>, String> {
        let filtered = Frame::new()?;
        loop {
            // SAFETY: the sink and the frame are live; the frame is reset after use.
            let code = unsafe { ff::av_buffersink_get_frame(self.sink, filtered.0) };
            if again(code) {
                break;
            }
            check("taking a scaled frame", code)?;
            let (codec, _) = match self.codec {
                Some(ref c) => c,
                None => {
                    let opened = self.open()?;
                    self.codec.insert(opened)
                }
            };
            // SAFETY: the codec is open; the frame is unreferenced after.
            let sent = unsafe { ff::avcodec_send_frame(*codec, filtered.0) };
            unsafe { ff::av_frame_unref(filtered.0) };
            check("encoding a frame", sent)?;
        }
        self.drain()
    }

    /// Packets the encoder has ready, into the file → the slots given back.
    fn drain(&mut self) -> Result<Vec<usize>, String> {
        let Some((codec, mux)) = self.codec.as_mut() else { return Ok(Vec::new()) };
        let packet = Packet::new()?;
        let mut done_to = None;
        loop {
            // SAFETY: as above.
            let code = unsafe { ff::avcodec_receive_packet(*codec, packet.0) };
            if again(code) {
                break;
            }
            check("taking a packet", code)?;
            // SAFETY: the packet is live and filled.
            done_to = Some(unsafe { (*packet.0).pts }).max(done_to);
            if !self.picture_out {
                self.picture_out = true;
                tracing::info!(frames = self.frames, "the video's first picture is out");
            }
            mux.write(&packet, *codec, Track::Picture)?;
        }
        if let Some(sound) = &mut self.sound {
            let codec = sound.codec();
            sound.pump(&mut |p| mux.write(p, codec, Track::Sound));
        }
        let mut freed = Vec::new();
        while let Some(&(pts, slot)) = self.inflight.front() {
            if done_to.is_none_or(|d| pts > d) {
                break;
            }
            self.inflight.pop_front();
            freed.push(slot);
        }
        Ok(freed)
    }

    /// The encoder and the file, for the first scaled frame.
    fn open(&mut self) -> Result<(*mut ff::AVCodecContext, Mux), String> {
        let s = &self.start;
        let name = cstring(s.codec.encoder())?;
        // SAFETY: as in `new`; the context is freed on every error path.
        unsafe {
            let encoder = ff::avcodec_find_encoder_by_name(name.as_ptr());
            if encoder.is_null() {
                return Err(format!("FFmpeg has no {} encoder", s.codec.encoder()));
            }
            let c = ff::avcodec_alloc_context3(encoder);
            if c.is_null() {
                return Err("no memory for the encoder".into());
            }
            let fail = |mut c: *mut ff::AVCodecContext, e: String| {
                ff::avcodec_free_context(&mut c);
                Err(e)
            };
            (*c).width = s.out_width as c_int;
            (*c).height = s.out_height as c_int;
            (*c).pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*c).time_base = ff::AVRational { num: 1, den: 1000 };
            (*c).framerate = ff::AVRational { num: s.fps as c_int, den: 1 };
            // A key frame every two seconds of frames: a player jumps fast.
            (*c).gop_size = (s.fps * 2) as c_int;
            (*c).max_b_frames = 0;
            // Said in the stream, so players turn it back into the same
            // colours: BT.709, limited range, as the filters convert.
            (*c).color_range = ff::AVColorRange::AVCOL_RANGE_MPEG;
            (*c).colorspace = ff::AVColorSpace::AVCOL_SPC_BT709;
            (*c).color_primaries = ff::AVColorPrimaries::AVCOL_PRI_BT709;
            (*c).color_trc = ff::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            (*c).hw_frames_ctx = ff::av_buffer_ref(ff::av_buffersink_get_hw_frames_ctx(self.sink));
            (*c).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            let mut opts = ptr::null_mut();
            // Constant quality: sharp text, few bytes while little moves.
            let (mode, qp) = (cstring("CQP")?, cstring(match s.codec { Codec::H264 => "22", Codec::Hevc => "24" })?);
            ff::av_dict_set(&mut opts, c"rc_mode".as_ptr(), mode.as_ptr(), 0);
            ff::av_dict_set(&mut opts, c"qp".as_ptr(), qp.as_ptr(), 0);
            // Each picture out as soon as it is encoded, not with the next
            // frame (FFmpeg's 2): the file's header takes its parameter sets
            // from the first one (`mux`), and a still screen gives no next
            // frame for minutes. Measured on the Ryzen 9 9900X's Radeon at 4K HEVC: the
            // first packet 0.06 s after its frame instead of with the next;
            // 300 frames in 3.70 s instead of 3.42 s, far above 60 a second.
            ff::av_dict_set(&mut opts, c"async_depth".as_ptr(), c"1".as_ptr(), 0);
            let level = s.codec.level(s.out_width, s.out_height, s.fps);
            (*c).level = level as c_int;
            let level = cstring(&level.to_string())?;
            ff::av_dict_set(&mut opts, c"level".as_ptr(), level.as_ptr(), 0);
            let opened = ff::avcodec_open2(c, encoder, &mut opts);
            ff::av_dict_free(&mut opts);
            if let Err(e) = check(&format!("opening {}", s.codec.encoder()), opened) {
                return fail(c, e);
            }
            match Mux::open(&s.path, c, self.sound.as_ref().map(audio::Track::codec)) {
                Ok(mux) => Ok((c, mux)),
                Err(e) => fail(c, e),
            }
        }
    }

    /// No more frames: everything still in the filters and the encoder
    /// into the file, the last frame shown until the recording's `end` (ms
    /// in, as frames are timed), and the file's end → its bytes.
    pub fn finish(&mut self, end: Option<u64>) -> Result<u64, String> {
        // SAFETY: a null frame tells the source the stream ended.
        check("ending the filters", unsafe { ff::av_buffersrc_add_frame_flags(self.source, ptr::null_mut(), 0) })?;
        self.pull()?;
        let Some((codec, _)) = self.codec.as_ref() else { return Ok(0) };
        // SAFETY: a null frame flushes the encoder.
        check("ending the encoder", unsafe { ff::avcodec_send_frame(*codec, ptr::null()) })?;
        self.drain()?;
        let (codec, mut mux) = self.codec.take().expect("checked above");
        if let Some(mut sound) = self.sound.take() {
            let c = sound.codec();
            sound.finish(&mut |p| mux.write(p, c, Track::Sound));
            self.sound_error = self.sound_error.take().or(sound.error);
        }
        // In the picture's time: from the first frame, as `push` counts.
        let end = end.zip(self.first_t).map(|(end, first)| end.saturating_sub(first) as i64);
        let bytes = mux.finish(end);
        let mut codec = codec;
        // SAFETY: the codec is no longer used.
        unsafe { ff::avcodec_free_context(&mut codec) };
        bytes
    }

    /// The finished file of `bytes` made plain ([`plain`]) → its bytes.
    /// Failed, the fragmented file stays: it plays nearly everywhere.
    pub fn make_plain(&self, bytes: u64) -> u64 {
        plain::remux(&self.start.path).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the video stays fragmented");
            bytes
        })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if let Some((mut codec, mux)) = self.codec.take() {
            let _ = mux.finish(None);
            // SAFETY: nothing uses it any more.
            unsafe { ff::avcodec_free_context(&mut codec) };
        }
        // SAFETY: frees the graph and its filters, once.
        unsafe { ff::avfilter_graph_free(&mut self.graph) };
    }
}

/// The DRM PRIME descriptor a frame owned, freed with it.
unsafe extern "C" fn free_descriptor(_: *mut std::ffi::c_void, data: *mut u8) {
    // SAFETY: made by Box::into_raw in `push`, freed only here.
    drop(unsafe { Box::from_raw(data.cast::<ff::AVDRMFrameDescriptor>()) });
}

/// The filters: the buffer as a DRM PRIME frame → a VAAPI surface → the
/// video's size in NV12.
unsafe fn graph(s: &Start, drm_frames: &Buf) -> Result<(*mut ff::AVFilterGraph, *mut ff::AVFilterContext, *mut ff::AVFilterContext), String> {
    // SAFETY (whole body): FFmpeg's filter graph calls in their documented
    // order, each checked; the graph is freed on every error path.
    unsafe {
        let mut graph = ff::avfilter_graph_alloc();
        if graph.is_null() {
            return Err("no memory for the filters".into());
        }
        let result = (|| {
            let source = ff::avfilter_graph_alloc_filter(graph, ff::avfilter_get_by_name(c"buffer".as_ptr()), c"in".as_ptr());
            if source.is_null() {
                return Err("no buffer source filter".to_string());
            }
            let params = ff::av_buffersrc_parameters_alloc();
            if params.is_null() {
                return Err("no memory for the source's parameters".into());
            }
            (*params).format = ff::AVPixelFormat::AV_PIX_FMT_DRM_PRIME as c_int;
            (*params).width = s.width as c_int;
            (*params).height = s.height as c_int;
            (*params).time_base = ff::AVRational { num: 1, den: 1000 };
            (*params).hw_frames_ctx = drm_frames.0;
            let set = ff::av_buffersrc_parameters_set(source, params);
            ff::av_free(params.cast());
            check("the source's parameters", set)?;
            check("the buffer source", ff::avfilter_init_str(source, ptr::null()))?;
            let mut sink = ptr::null_mut();
            check("the buffer sink", ff::avfilter_graph_create_filter(&mut sink, ff::avfilter_get_by_name(c"buffersink".as_ptr()), c"out".as_ptr(), ptr::null(), ptr::null_mut(), graph))?;
            let chain = cstring(&format!("hwmap=mode=read+direct:derive_device=vaapi,scale_vaapi=w={}:h={}:format=nv12:out_color_matrix=bt709:out_range=tv", s.out_width, s.out_height))?;
            let mut outputs = ff::avfilter_inout_alloc();
            let mut inputs = ff::avfilter_inout_alloc();
            (*outputs).name = ff::av_strdup(c"in".as_ptr());
            (*outputs).filter_ctx = source;
            (*inputs).name = ff::av_strdup(c"out".as_ptr());
            (*inputs).filter_ctx = sink;
            let parsed = ff::avfilter_graph_parse_ptr(graph, chain.as_ptr(), &mut inputs, &mut outputs, ptr::null_mut());
            ff::avfilter_inout_free(&mut inputs);
            ff::avfilter_inout_free(&mut outputs);
            check("the filters (hwmap, scale_vaapi)", parsed)?;
            check("setting the filters up", ff::avfilter_graph_config(graph, ptr::null_mut()))?;
            Ok((source, sink))
        })();
        match result {
            Ok((source, sink)) => Ok((graph, source, sink)),
            Err(e) => {
                ff::avfilter_graph_free(&mut graph);
                Err(e)
            }
        }
    }
}
