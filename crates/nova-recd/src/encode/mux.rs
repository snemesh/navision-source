// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The video file: the picture's stream and maybe the sound's in a
//! fragmented MP4, each fragment starting at a key frame, so what is
//! written plays even if the end never comes. A picture shows until the
//! next one, the last until the recording ended: the screen only gives
//! frames when it changes, so a still screen gives none for seconds.
//!
//! The header is written with the first picture, its parameter sets taken
//! from that key frame ([`super::params`]): the encoder's own global header
//! can differ from what the driver wrote.

use super::av::{check, cstring, Packet};
use super::params::{parameter_sets, Kind};
use ffmpeg_sys_next as ff;
use std::{ffi::c_int, ptr};

/// Sound packets held for the first picture at most: ten minutes of AAC
/// (1024 samples at 48 kHz each, ~430 bytes at 160 kbit/s; about 12 MB).
/// The encoder gives each picture as soon as it is encoded (`async_depth`
/// 1, [`super::Encoder`]), so the queue holds what comes while the first
/// one is encoded; the limit is for an encoder that gives none. Past it
/// the sound is refused with an error (the recording says its sound
/// broke) rather than the header written with sets the pictures may not
/// have been encoded with: a green video (2026-11-16).
const EARLY_SOUND_MAX: usize = 10 * 60 * 48_000 / 1024;

pub struct Mux {
    format: *mut ff::AVFormatContext,
    stream: *mut ff::AVStream,
    sound: *mut ff::AVStream,
    path: String,
    /// The header is written: packets go into the file.
    started: bool,
    ended: bool,
    /// Sound that came before the first picture, in its encoder's time.
    early_sound: Vec<(Packet, ff::AVRational)>,
    /// How many may wait ([`EARLY_SOUND_MAX`]; smaller in tests).
    early_max: usize,
    /// The last picture, held until the next says how long it shows.
    held: Option<Packet>,
    /// The time base the encoder gives pictures in.
    picture_base: ff::AVRational,
}

/// Which stream a packet is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Picture,
    Sound,
}

impl Mux {
    /// The file at `path` for what `codec` encodes, and `sound` beside it.
    pub fn open(path: &str, codec: *const ff::AVCodecContext, sound: Option<*const ff::AVCodecContext>) -> Result<Self, String> {
        let c_path = cstring(path)?;
        let mut format = ptr::null_mut();
        // SAFETY: FFmpeg's muxing calls in order, each checked; the context
        // is freed on every error path (Drop).
        unsafe {
            // null_mut: FFmpeg 4.4 (Ubuntu 22.04) takes a `*mut` format, later ones `*const`.
            check("an MP4 file", ff::avformat_alloc_output_context2(&mut format, ptr::null_mut(), c"mp4".as_ptr(), c_path.as_ptr()))?;
            let picture_base = (*codec).time_base;
            let mut mux = Self {
                format,
                stream: ptr::null_mut(),
                sound: ptr::null_mut(),
                path: path.into(),
                started: false,
                ended: true,
                early_sound: Vec::new(),
                early_max: EARLY_SOUND_MAX,
                held: None,
                picture_base,
            };
            mux.stream = stream(format, codec)?;
            if let Some(sound) = sound {
                mux.sound = stream(format, sound)?;
            }
            check(&format!("opening {path}"), ff::avio_open(&mut (*format).pb, c_path.as_ptr(), ff::AVIO_FLAG_WRITE as c_int))?;
            mux.ended = false;
            Ok(mux)
        }
    }

    /// The file's header, the picture's parameter sets taken from `first`
    /// (its first packet) when it carries them; then the early sound.
    fn start(&mut self, first: Option<&Packet>) -> Result<(), String> {
        // SAFETY: before the header the streams' parameters are ours to
        // change; the extradata is FFmpeg's allocation, padded as it asks.
        unsafe {
            let par = (*self.stream).codecpar;
            let kind = match (*par).codec_id {
                ff::AVCodecID::AV_CODEC_ID_HEVC => Some(Kind::Hevc),
                ff::AVCodecID::AV_CODEC_ID_H264 => Some(Kind::H264),
                _ => None,
            };
            if let (Some(kind), Some(p)) = (kind, first) {
                let data = if (*p.0).data.is_null() { &[][..] } else { std::slice::from_raw_parts((*p.0).data, (*p.0).size as usize) };
                let sets = parameter_sets(kind, data);
                if !sets.is_empty() {
                    let extra = ff::av_mallocz(sets.len() + ff::AV_INPUT_BUFFER_PADDING_SIZE as usize).cast::<u8>();
                    if extra.is_null() {
                        return Err("no memory for the parameter sets".into());
                    }
                    ptr::copy_nonoverlapping(sets.as_ptr(), extra, sets.len());
                    ff::av_freep(ptr::addr_of_mut!((*par).extradata).cast());
                    (*par).extradata = extra;
                    (*par).extradata_size = sets.len() as c_int;
                }
            }
            let mut opts = ptr::null_mut();
            ff::av_dict_set(&mut opts, c"movflags".as_ptr(), c"frag_keyframe+empty_moov+default_base_moof".as_ptr(), 0);
            let written = ff::avformat_write_header(self.format, &mut opts);
            ff::av_dict_free(&mut opts);
            check("the file's header", written)?;
            self.started = true;
            for (packet, base) in std::mem::take(&mut self.early_sound) {
                (*packet.0).stream_index = (*self.sound).index;
                ff::av_packet_rescale_ts(packet.0, base, (*self.sound).time_base);
                check("writing a packet", ff::av_interleaved_write_frame(self.format, packet.0))?;
            }
            Ok(())
        }
    }

    /// Write `packet` of `codec`, of `track` (a picture once the next comes).
    pub fn write(&mut self, packet: &Packet, codec: *const ff::AVCodecContext, track: Track) -> Result<(), String> {
        let stream = match track {
            Track::Picture => self.stream,
            Track::Sound if self.sound.is_null() => return Err("the file has no sound".into()),
            Track::Sound => self.sound,
        };
        // SAFETY: the packet is filled, the stream and file open; writing
        // takes the packet's data and resets it.
        unsafe {
            if !self.started {
                if track == Track::Sound {
                    // Held in its encoder's time: the header may change the stream's.
                    if self.early_sound.len() >= self.early_max {
                        return Err(format!("no picture from the video encoder for {} sound packets: the sound stops", self.early_sound.len()));
                    }
                    let early = Packet::new()?;
                    ff::av_packet_move_ref(early.0, packet.0);
                    self.early_sound.push((early, (*codec).time_base));
                    return Ok(());
                }
                self.start(Some(packet))?;
            }
            (*packet.0).stream_index = (*stream).index;
            ff::av_packet_rescale_ts(packet.0, (*codec).time_base, (*stream).time_base);
            if track == Track::Sound {
                return check("writing a packet", ff::av_interleaved_write_frame(self.format, packet.0)).map(drop);
            }
            let next = Packet::new()?;
            ff::av_packet_move_ref(next.0, packet.0);
            let pts = (*next.0).pts;
            match self.held.replace(next) {
                Some(held) => self.release(held, Some(pts)),
                None => Ok(()),
            }
        }
    }

    /// Picture `held` written, shown until `until` (the stream's time) if
    /// that is after it; else as long as the one before (FFmpeg's guess).
    fn release(&mut self, held: Packet, until: Option<i64>) -> Result<(), String> {
        // SAFETY: the packet is filled and in the stream's time; the file is open.
        unsafe {
            if let Some(until) = until.filter(|&u| u > (*held.0).pts) {
                (*held.0).duration = until - (*held.0).pts;
            }
            check("writing a packet", ff::av_interleaved_write_frame(self.format, held.0)).map(drop)
        }
    }

    /// The file's end, the last picture shown until `end` (the encoder's
    /// time, from the first picture) → its size.
    pub fn finish(mut self, end: Option<i64>) -> Result<u64, String> {
        if !self.started {
            self.start(None)?;
        }
        let last = match self.held.take() {
            // SAFETY: the stream is the file's.
            Some(held) => self.release(held, end.map(|e| unsafe { ff::av_rescale_q(e, self.picture_base, (*self.stream).time_base) })),
            None => Ok(()),
        };
        self.ended = true;
        // SAFETY: the header was written; the file is closed once.
        unsafe {
            let trailer = ff::av_write_trailer(self.format);
            ff::avio_closep(&mut (*self.format).pb);
            last?;
            check("the file's end", trailer)?;
        }
        std::fs::metadata(&self.path).map(|m| m.len()).map_err(|e| format!("{}: {e}", self.path))
    }
}

/// A stream of `format` for what `codec` encodes.
///
/// # Safety
/// `format` is an output context before its header; `codec` is open.
unsafe fn stream(format: *mut ff::AVFormatContext, codec: *const ff::AVCodecContext) -> Result<*mut ff::AVStream, String> {
    // SAFETY: as the function says.
    unsafe {
        let stream = ff::avformat_new_stream(format, ptr::null());
        if stream.is_null() {
            return Err("no memory for a stream".into());
        }
        check("the stream's parameters", ff::avcodec_parameters_from_context((*stream).codecpar, codec))?;
        apple_tag((*stream).codecpar);
        (*stream).time_base = (*codec).time_base;
        Ok(stream)
    }
}

/// HEVC as `hvc1`, its parameter sets in the header: Apple's players play
/// no other (FFmpeg's default is `hev1`, QuickTime refuses the file).
///
/// # Safety
/// `par` is a stream's parameters, before the file's header is written.
pub unsafe fn apple_tag(par: *mut ff::AVCodecParameters) {
    // SAFETY: as the function says.
    unsafe {
        if (*par).codec_id == ff::AVCodecID::AV_CODEC_ID_HEVC {
            (*par).codec_tag = u32::from_le_bytes(*b"hvc1");
        }
    }
}

impl Drop for Mux {
    fn drop(&mut self) {
        // SAFETY: closes the file if `finish` did not, then frees the context once.
        unsafe {
            if !self.ended && self.started {
                if let Some(held) = self.held.take() {
                    let _ = self.release(held, None);
                }
                ff::av_write_trailer(self.format);
            }
            if !(*self.format).pb.is_null() {
                ff::avio_closep(&mut (*self.format).pb);
            }
            ff::avformat_free_context(self.format);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::av::Frame;
    use super::*;

    /// Two grey pictures at `times` ms, encoded by FFmpeg's own MPEG-4
    /// encoder (always there) into `path`, the recording ended at `end`.
    fn record(path: &str, times: &[i64], end: Option<i64>) {
        // SAFETY: FFmpeg's encoding calls in order, each checked.
        unsafe {
            let encoder = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_MPEG4);
            assert!(!encoder.is_null());
            let mut c = ff::avcodec_alloc_context3(encoder);
            (*c).width = 64;
            (*c).height = 64;
            (*c).pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;
            (*c).time_base = ff::AVRational { num: 1, den: 1000 };
            (*c).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            check("open", ff::avcodec_open2(c, encoder, ptr::null_mut())).unwrap();
            let mut mux = Mux::open(path, c, None).unwrap();
            let frame = Frame::new().unwrap();
            (*frame.0).width = 64;
            (*frame.0).height = 64;
            (*frame.0).format = ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int;
            check("buffer", ff::av_frame_get_buffer(frame.0, 0)).unwrap();
            let packet = Packet::new().unwrap();
            let drain = |mux: &mut Mux| {
                while ff::avcodec_receive_packet(c, packet.0) >= 0 {
                    mux.write(&packet, c, Track::Picture).unwrap();
                }
            };
            for &t in times {
                ff::av_frame_make_writable(frame.0);
                for plane in 0..3 {
                    let lines = if plane == 0 { 64 } else { 32 };
                    std::ptr::write_bytes((*frame.0).data[plane], 128, ((*frame.0).linesize[plane] * lines) as usize);
                }
                (*frame.0).pts = t;
                check("send", ff::avcodec_send_frame(c, frame.0)).unwrap();
                drain(&mut mux);
            }
            ff::avcodec_send_frame(c, ptr::null());
            drain(&mut mux);
            mux.finish(end).unwrap();
            ff::avcodec_free_context(&mut c);
        }
    }

    /// The file's length in ms, as a player reads it.
    fn length(path: &str) -> i64 {
        let c_path = cstring(path).unwrap();
        // SAFETY: opened, probed and closed in order.
        unsafe {
            let mut input = ptr::null_mut();
            check("read", ff::avformat_open_input(&mut input, c_path.as_ptr(), ptr::null_mut(), ptr::null_mut())).unwrap();
            check("probe", ff::avformat_find_stream_info(input, ptr::null_mut())).unwrap();
            let stream = *(*input).streams;
            let ms = ff::av_rescale_q((*stream).duration, (*stream).time_base, ff::AVRational { num: 1, den: 1000 });
            ff::avformat_close_input(&mut input);
            ms
        }
    }

    /// FFmpeg's own AAC encoder of 48 kHz stereo, its time in samples.
    unsafe fn aac() -> *mut ff::AVCodecContext {
        // SAFETY: FFmpeg's calls in order, each checked.
        unsafe {
            let encoder = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_AAC);
            assert!(!encoder.is_null());
            let c = ff::avcodec_alloc_context3(encoder);
            (*c).sample_fmt = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP;
            (*c).sample_rate = 48_000;
            ff::av_channel_layout_default(&mut (*c).ch_layout, 2);
            (*c).bit_rate = 160_000;
            (*c).time_base = ff::AVRational { num: 1, den: 48_000 };
            (*c).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            check("open aac", ff::avcodec_open2(c, encoder, ptr::null_mut())).unwrap();
            c
        }
    }

    /// A 440 Hz tone's frames of `c` from sample `from` until `until`, each
    /// encoded packet into `mux` → the packets written and the first refusal.
    unsafe fn tone(mux: &mut Mux, c: *mut ff::AVCodecContext, from: &mut i64, until: i64) -> (usize, Option<String>) {
        // SAFETY: FFmpeg's calls in order, each checked.
        unsafe {
            let (frame, packet) = (Frame::new().unwrap(), Packet::new().unwrap());
            let mut written = 0;
            let size = (*c).frame_size as i64;
            while *from + size <= until {
                (*frame.0).nb_samples = size as c_int;
                (*frame.0).format = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP as c_int;
                (*frame.0).sample_rate = 48_000;
                ff::av_channel_layout_default(&mut (*frame.0).ch_layout, 2);
                check("buffer", ff::av_frame_get_buffer(frame.0, 0)).unwrap();
                for ch in 0..2 {
                    let data = (*frame.0).data[ch].cast::<f32>();
                    for i in 0..size {
                        *data.add(i as usize) = (2.0 * std::f32::consts::PI * 440.0 * (*from + i) as f32 / 48_000.0).sin() * 0.3;
                    }
                }
                (*frame.0).pts = *from;
                check("send", ff::avcodec_send_frame(c, frame.0)).unwrap();
                ff::av_frame_unref(frame.0);
                while ff::avcodec_receive_packet(c, packet.0) >= 0 {
                    // As the sound track does: the first refusal ends it.
                    if let Err(e) = mux.write(&packet, c, Track::Sound) {
                        return (written, Some(e));
                    }
                    written += 1;
                }
                *from += size;
            }
            (written, None)
        }
    }

    /// Per stream of the file at `path` (picture first): its packets, the
    /// first one's time and the stream's length in ms, its packets in order.
    unsafe fn tracks(path: &str) -> Vec<(usize, i64, i64, bool)> {
        let c_path = cstring(path).unwrap();
        // SAFETY: opened, read and closed in order.
        unsafe {
            let mut input = ptr::null_mut();
            check("read", ff::avformat_open_input(&mut input, c_path.as_ptr(), ptr::null_mut(), ptr::null_mut())).unwrap();
            check("probe", ff::avformat_find_stream_info(input, ptr::null_mut())).unwrap();
            let n = (*input).nb_streams as usize;
            let mut counts = vec![0; n];
            let mut last = vec![i64::MIN; n];
            let mut first = vec![None; n];
            let mut ordered = vec![true; n];
            let packet = Packet::new().unwrap();
            while ff::av_read_frame(input, packet.0) >= 0 {
                let i = (*packet.0).stream_index as usize;
                counts[i] += 1;
                let s = *(*input).streams.add(i);
                first[i].get_or_insert(ff::av_rescale_q((*packet.0).pts, (*s).time_base, ff::AVRational { num: 1, den: 1000 }));
                ordered[i] &= (*packet.0).dts > last[i];
                last[i] = (*packet.0).dts;
                ff::av_packet_unref(packet.0);
            }
            let ms = |i: usize| {
                let s = *(*input).streams.add(i);
                ff::av_rescale_q((*s).duration, (*s).time_base, ff::AVRational { num: 1, den: 1000 })
            };
            let out = (0..n).map(|i| (counts[i], first[i].unwrap_or(i64::MIN), ms(i), ordered[i])).collect();
            ff::avformat_close_input(&mut input);
            out
        }
    }

    /// Sound encoded before the first picture comes out (the encoder holds
    /// it until a later frame) waits for the header and loses nothing: all
    /// of it in the file, in order, starting and ending where it did when
    /// the header was written before anything (the file before the
    /// first-frame header); and the sound ends within a frame of the pictures.
    #[test]
    fn sound_before_the_first_picture_keeps_its_place_and_its_end() {
        let dir = std::env::temp_dir().join(format!("nova-recd-mux-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = Vec::new();
        for name in ["old", "held"] {
            let path = dir.join(format!("{name}.mp4")).to_string_lossy().into_owned();
            // SAFETY: FFmpeg's calls in order, each checked.
            unsafe {
                let v = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_MPEG4);
                let mut vc = ff::avcodec_alloc_context3(v);
                (*vc).width = 64;
                (*vc).height = 64;
                (*vc).pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;
                (*vc).time_base = ff::AVRational { num: 1, den: 1000 };
                (*vc).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
                check("open", ff::avcodec_open2(vc, v, ptr::null_mut())).unwrap();
                let mut ac = aac();
                let mut mux = Mux::open(&path, vc, Some(ac)).unwrap();
                if name == "old" {
                    mux.start(None).unwrap();
                }
                let mut samples = 0;
                // One second of sound before the encoder gives a picture.
                let mut sound = tone(&mut mux, ac, &mut samples, 48_000).0;
                assert_eq!(mux.started, name == "old", "{name}: the header waits for a picture");
                let frame = Frame::new().unwrap();
                (*frame.0).width = 64;
                (*frame.0).height = 64;
                (*frame.0).format = ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int;
                check("buffer", ff::av_frame_get_buffer(frame.0, 0)).unwrap();
                let packet = Packet::new().unwrap();
                let mut pictures = 0;
                for t in [0i64, 1000, 1500] {
                    ff::av_frame_make_writable(frame.0);
                    for plane in 0..3 {
                        let lines = if plane == 0 { 64 } else { 32 };
                        ptr::write_bytes((*frame.0).data[plane], (t / 8) as u8, ((*frame.0).linesize[plane] * lines) as usize);
                    }
                    (*frame.0).pts = t;
                    check("send", ff::avcodec_send_frame(vc, frame.0)).unwrap();
                    while ff::avcodec_receive_packet(vc, packet.0) >= 0 {
                        mux.write(&packet, vc, Track::Picture).unwrap();
                        pictures += 1;
                    }
                    sound += tone(&mut mux, ac, &mut samples, 48 * (t + 500)).0;
                }
                ff::avcodec_send_frame(vc, ptr::null());
                while ff::avcodec_receive_packet(vc, packet.0) >= 0 {
                    mux.write(&packet, vc, Track::Picture).unwrap();
                    pictures += 1;
                }
                ff::avcodec_send_frame(ac, ptr::null());
                while ff::avcodec_receive_packet(ac, packet.0) >= 0 {
                    mux.write(&packet, ac, Track::Sound).unwrap();
                    sound += 1;
                }
                mux.finish(Some(2000)).unwrap();
                ff::avcodec_free_context(&mut vc);
                ff::avcodec_free_context(&mut ac);
                for made_plain in [false, true] {
                    if made_plain {
                        super::super::plain::remux(&path).unwrap();
                    }
                    let t = tracks(&path);
                    let (picture, heard) = (t[0], t[1]);
                    assert_eq!((picture.0, heard.0), (pictures, sound), "{name} (plain {made_plain}): every packet in the file");
                    assert!(picture.3 && heard.3, "{name} (plain {made_plain}): each stream in order");
                    // AAC's frames are 1024 samples (21.3 ms).
                    let (picture_end, heard_end) = (picture.1 + picture.2, heard.1 + heard.2);
                    assert!((picture_end - heard_end).abs() <= 22, "{name} (plain {made_plain}): ends {picture_end} and {heard_end} ms");
                    files.push(((made_plain, name), t));
                }
            }
        }
        for ((plain, name), t) in &files {
            let old = &files.iter().find(|((p, n), _)| p == plain && *n == "old").expect("the old file first").1;
            assert_eq!(t, old, "{name} (plain {plain}): starts, ends and holds what the old file does");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A still screen with sound: the encoder gives no picture while more
    /// sound comes than the queue holds (`early_max` small instead of ten
    /// minutes). The sound is refused, saying so, the header is not written
    /// with the encoder's own sets, and the picture that comes later decodes
    /// as encoded, the sound held before it in the file.
    #[test]
    fn a_still_screen_with_more_sound_than_the_queue_holds_keeps_the_picture_right() {
        // SAFETY: FFmpeg's calls in order, each checked.
        unsafe {
            let Some(mut header) = x265("sao=0:sign-hide=0") else { return eprintln!("skipped: no libx265") };
            let mut c = x265("sao=1:sign-hide=1:repeat-headers=1").expect("libx265 opened once");
            ff::av_freep(ptr::addr_of_mut!((*c).extradata).cast());
            let size = (*header).extradata_size as usize;
            (*c).extradata = ff::av_mallocz(size + ff::AV_INPUT_BUFFER_PADDING_SIZE as usize).cast();
            ptr::copy_nonoverlapping((*header).extradata, (*c).extradata, size);
            (*c).extradata_size = size as c_int;
            ff::avcodec_free_context(&mut header);
            let mut ac = aac();
            let dir = std::env::temp_dir().join(format!("nova-recd-mux-still-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("v.mp4").to_string_lossy().into_owned();
            let mut mux = Mux::open(&path, c, Some(ac)).unwrap();
            mux.early_max = 20;
            let mut samples = 0;
            // A second of sound, ~47 packets, and no picture.
            let (held, refused) = tone(&mut mux, ac, &mut samples, 48_000);
            assert_eq!(held, 20, "the queue holds its limit");
            assert!(refused.is_some_and(|e| e.contains("no picture")), "the rest is refused, saying why");
            assert!(!mux.started, "no header with the encoder's own sets");
            let frame = Frame::new().unwrap();
            (*frame.0).width = 128;
            (*frame.0).height = 128;
            (*frame.0).format = ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int;
            check("buffer", ff::av_frame_get_buffer(frame.0, 0)).unwrap();
            for y in 0..128 {
                for x in 0..128 {
                    *(*frame.0).data[0].add(y * (*frame.0).linesize[0] as usize + x) = luma(x, y);
                }
            }
            for plane in 1..3 {
                ptr::write_bytes((*frame.0).data[plane], 128, ((*frame.0).linesize[plane] * 64) as usize);
            }
            (*frame.0).pts = 0;
            check("send", ff::avcodec_send_frame(c, frame.0)).unwrap();
            ff::avcodec_send_frame(c, ptr::null());
            let packet = Packet::new().unwrap();
            while ff::avcodec_receive_packet(c, packet.0) >= 0 {
                mux.write(&packet, c, Track::Picture).unwrap();
            }
            mux.finish(Some(1000)).unwrap();
            ff::avcodec_free_context(&mut c);
            ff::avcodec_free_context(&mut ac);
            for made_plain in [false, true] {
                if made_plain {
                    super::super::plain::remux(&path).unwrap();
                }
                let off = first_picture_off(&path);
                assert!(off < 4.0, "plain {made_plain}: the picture as encoded, off by {off:.1}");
                assert_eq!(tracks(&path)[1].0, 20, "plain {made_plain}: the held sound is in the file");
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// An x265 encoder of 128×128 YUV 4:2:0 with `params`, its global
    /// header made; `None` without libx265.
    unsafe fn x265(params: &str) -> Option<*mut ff::AVCodecContext> {
        // SAFETY: FFmpeg's calls in order, each checked.
        unsafe {
            let encoder = ff::avcodec_find_encoder_by_name(c"libx265".as_ptr());
            if encoder.is_null() {
                return None;
            }
            let c = ff::avcodec_alloc_context3(encoder);
            (*c).width = 128;
            (*c).height = 128;
            (*c).pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;
            (*c).time_base = ff::AVRational { num: 1, den: 1000 };
            (*c).max_b_frames = 0;
            (*c).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            let mut opts = ptr::null_mut();
            let params = cstring(&format!("log-level=none:{params}")).unwrap();
            ff::av_dict_set(&mut opts, c"x265-params".as_ptr(), params.as_ptr(), 0);
            check("open x265", ff::avcodec_open2(c, encoder, &mut opts)).unwrap();
            ff::av_dict_free(&mut opts);
            Some(c)
        }
    }

    /// The luma at (x, y) of the test picture.
    fn luma(x: usize, y: usize) -> u8 {
        (16 + (x + 2 * y) % 200) as u8
    }

    /// Mean difference of the first picture of the file at `path` from the test picture.
    unsafe fn first_picture_off(path: &str) -> f64 {
        let c_path = cstring(path).unwrap();
        // SAFETY: FFmpeg's demuxing and decoding calls in order, each checked.
        unsafe {
            let mut input = ptr::null_mut();
            check("read", ff::avformat_open_input(&mut input, c_path.as_ptr(), ptr::null_mut(), ptr::null_mut())).unwrap();
            check("probe", ff::avformat_find_stream_info(input, ptr::null_mut())).unwrap();
            let par = (*(*(*input).streams)).codecpar;
            let decoder = ff::avcodec_find_decoder((*par).codec_id);
            let mut d = ff::avcodec_alloc_context3(decoder);
            check("parameters", ff::avcodec_parameters_to_context(d, par)).unwrap();
            check("open decoder", ff::avcodec_open2(d, decoder, ptr::null_mut())).unwrap();
            let (packet, frame) = (Packet::new().unwrap(), Frame::new().unwrap());
            let mut got = false;
            while !got && ff::av_read_frame(input, packet.0) >= 0 {
                ff::avcodec_send_packet(d, packet.0);
                ff::av_packet_unref(packet.0);
                got = ff::avcodec_receive_frame(d, frame.0) >= 0;
            }
            if !got {
                ff::avcodec_send_packet(d, ptr::null());
                got = ff::avcodec_receive_frame(d, frame.0) >= 0;
            }
            assert!(got, "a picture decodes");
            let mut off = 0.0;
            for y in 0..128 {
                for x in 0..128 {
                    let v = *(*frame.0).data[0].add(y * (*frame.0).linesize[0] as usize + x);
                    off += (f64::from(v) - f64::from(luma(x, y))).abs();
                }
            }
            ff::avcodec_free_context(&mut d);
            ff::avformat_close_input(&mut input);
            off / (128.0 * 128.0)
        }
    }

    /// The encoder's global header from other settings than its stream (as
    /// radeonsi's HEVC PPS differs from FFmpeg's): the file still decodes,
    /// its header taken from the first key frame. Fails without that.
    #[test]
    fn the_header_has_the_parameter_sets_the_pictures_were_encoded_with() {
        // SAFETY: FFmpeg's calls in order, each checked.
        unsafe {
            let Some(mut header) = x265("sao=0:sign-hide=0") else { return eprintln!("skipped: no libx265") };
            let mut c = x265("sao=1:sign-hide=1:repeat-headers=1").expect("libx265 opened once");
            // The stream's header is the other encoder's.
            ff::av_freep(ptr::addr_of_mut!((*c).extradata).cast());
            let size = (*header).extradata_size as usize;
            (*c).extradata = ff::av_mallocz(size + ff::AV_INPUT_BUFFER_PADDING_SIZE as usize).cast();
            ptr::copy_nonoverlapping((*header).extradata, (*c).extradata, size);
            (*c).extradata_size = size as c_int;
            ff::avcodec_free_context(&mut header);
            let dir = std::env::temp_dir().join(format!("nova-recd-mux-sets-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("v.mp4").to_string_lossy().into_owned();
            let mut mux = Mux::open(&path, c, None).unwrap();
            let frame = Frame::new().unwrap();
            (*frame.0).width = 128;
            (*frame.0).height = 128;
            (*frame.0).format = ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int;
            check("buffer", ff::av_frame_get_buffer(frame.0, 0)).unwrap();
            let packet = Packet::new().unwrap();
            for t in [0, 40, 80] {
                ff::av_frame_make_writable(frame.0);
                for y in 0..128 {
                    for x in 0..128 {
                        *(*frame.0).data[0].add(y * (*frame.0).linesize[0] as usize + x) = luma(x, y);
                    }
                }
                for plane in 1..3 {
                    ptr::write_bytes((*frame.0).data[plane], 128, ((*frame.0).linesize[plane] * 64) as usize);
                }
                (*frame.0).pts = t;
                check("send", ff::avcodec_send_frame(c, frame.0)).unwrap();
                while ff::avcodec_receive_packet(c, packet.0) >= 0 {
                    mux.write(&packet, c, Track::Picture).unwrap();
                }
            }
            ff::avcodec_send_frame(c, ptr::null());
            while ff::avcodec_receive_packet(c, packet.0) >= 0 {
                mux.write(&packet, c, Track::Picture).unwrap();
            }
            mux.finish(Some(120)).unwrap();
            ff::avcodec_free_context(&mut c);
            let off = first_picture_off(&path);
            assert!(off < 4.0, "the picture as encoded, not garbage: off by {off:.1} on average");
            // Made plain, it stays so.
            super::super::plain::remux(&path).unwrap();
            let off = first_picture_off(&path);
            assert!(off < 4.0, "made plain: off by {off:.1} on average");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn the_last_picture_shows_until_the_recording_ended() {
        let dir = std::env::temp_dir().join(format!("nova-recd-mux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ended, guessed) = (dir.join("ended.mp4"), dir.join("guessed.mp4"));
        // A still screen: a picture at the start, one 4.3 s in, the end at 7.334 s.
        record(&ended.to_string_lossy(), &[0, 4300], Some(7334));
        record(&guessed.to_string_lossy(), &[0, 4300], None);
        assert_eq!(length(&ended.to_string_lossy()), 7334, "as long as the recording");
        assert_eq!(length(&guessed.to_string_lossy()), 8600, "without the end, the last picture lasts as the one before");
        // Made plain, it stays so long.
        assert_eq!(super::super::plain::remux(&ended.to_string_lossy()).map(|_| length(&ended.to_string_lossy())), Ok(7334));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
