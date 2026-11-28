// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The finished video as a plain MP4: its streams copied, not encoded
//! again, out of the fragments into one file whose index and length come
//! first (`faststart`), as a Mac writes them. QuickTime is particular about
//! a fragmented file with no length in its header; this one every player
//! opens, and a browser starts it before it has it all. The copy is made
//! beside the file and takes its place only when whole: stopped halfway,
//! the fragmented file is still there.

use super::av::{check, cstring, Packet};
use super::mux::apple_tag;
use ffmpeg_sys_next as ff;
use std::{
    ffi::c_int,
    path::{Path, PathBuf},
    ptr,
};

/// The copy being made, beside `path`.
fn part(path: &Path) -> PathBuf {
    let name = path.file_name().map_or_else(Default::default, |n| n.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.plain"))
}

/// `path` made plain in place → its bytes.
pub fn remux(path: &str) -> Result<u64, String> {
    let to = part(Path::new(path));
    let made = copy(path, &to.to_string_lossy());
    let renamed = made.and_then(|()| std::fs::rename(&to, path).map_err(|e| format!("{}: {e}", to.display())));
    if renamed.is_err() {
        let _ = std::fs::remove_file(&to);
    }
    renamed?;
    std::fs::metadata(path).map(|m| m.len()).map_err(|e| format!("{path}: {e}"))
}

/// Every stream of `from` copied into a new MP4 at `to`.
fn copy(from: &str, to: &str) -> Result<(), String> {
    let (c_from, c_to) = (cstring(from)?, cstring(to)?);
    let mut input = Input(ptr::null_mut());
    let mut output = Output(ptr::null_mut(), false);
    // SAFETY: FFmpeg's demuxing and muxing calls in order, each checked;
    // both contexts are freed on every path (Drop).
    unsafe {
        check(&format!("reading {from}"), ff::avformat_open_input(&mut input.0, c_from.as_ptr(), ptr::null_mut(), ptr::null_mut()))?;
        check("its streams", ff::avformat_find_stream_info(input.0, ptr::null_mut()))?;
        check("a plain MP4", ff::avformat_alloc_output_context2(&mut output.0, ptr::null_mut(), c"mp4".as_ptr(), c_to.as_ptr()))?;
        let streams = (*input.0).nb_streams as usize;
        for i in 0..streams {
            let from = *(*input.0).streams.add(i);
            let stream = ff::avformat_new_stream(output.0, ptr::null());
            if stream.is_null() {
                return Err("no memory for a stream".into());
            }
            check("the stream's parameters", ff::avcodec_parameters_copy((*stream).codecpar, (*from).codecpar))?;
            (*(*stream).codecpar).codec_tag = 0;
            apple_tag((*stream).codecpar);
            (*stream).time_base = (*from).time_base;
        }
        check(&format!("opening {to}"), ff::avio_open(&mut (*output.0).pb, c_to.as_ptr(), ff::AVIO_FLAG_WRITE as c_int))?;
        let mut opts = ptr::null_mut();
        ff::av_dict_set(&mut opts, c"movflags".as_ptr(), c"+faststart".as_ptr(), 0);
        let written = ff::avformat_write_header(output.0, &mut opts);
        ff::av_dict_free(&mut opts);
        check("the plain file's header", written)?;
        output.1 = true;
        // Each stream's last packet is held: read back from fragments it
        // may not say how long it lasts, and the stream's length does.
        let mut held: Vec<Option<Packet>> = (0..streams).map(|_| None).collect();
        loop {
            let packet = Packet::new()?;
            let read = ff::av_read_frame(input.0, packet.0);
            if read == ff::AVERROR_EOF {
                break;
            }
            check("reading a packet", read)?;
            let i = (*packet.0).stream_index as usize;
            if let Some(earlier) = held.get_mut(i).and_then(|h| h.replace(packet)) {
                put(&input, &output, earlier)?;
            }
        }
        for last in held.into_iter().flatten() {
            let from = *(*input.0).streams.add((*last.0).stream_index as usize);
            let start = if (*from).start_time == ff::AV_NOPTS_VALUE { 0 } else { (*from).start_time };
            let end = start + (*from).duration;
            if (*from).duration > 0 && end > (*last.0).pts {
                (*last.0).duration = end - (*last.0).pts;
            }
            put(&input, &output, last)?;
        }
        output.1 = false;
        check("the plain file's end", ff::av_write_trailer(output.0))?;
    }
    Ok(())
}

/// `packet` of the input into the same stream of the output.
///
/// # Safety
/// Both files are open, the output's header written, its streams the input's.
unsafe fn put(input: &Input, output: &Output, packet: Packet) -> Result<(), String> {
    // SAFETY: as the function says.
    unsafe {
        let i = (*packet.0).stream_index as usize;
        let (from, to) = (*(*input.0).streams.add(i), *(*output.0).streams.add(i));
        ff::av_packet_rescale_ts(packet.0, (*from).time_base, (*to).time_base);
        (*packet.0).pos = -1;
        check("copying a packet", ff::av_interleaved_write_frame(output.0, packet.0)).map(drop)
    }
}

struct Input(*mut ff::AVFormatContext);

impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: takes null too, and nulls the pointer.
        unsafe { ff::avformat_close_input(&mut self.0) };
    }
}

/// The plain file; `.1` while its header is written and its trailer not.
struct Output(*mut ff::AVFormatContext, bool);

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: closes the file if open and frees the context, once.
        unsafe {
            if self.0.is_null() {
                return;
            }
            if self.1 {
                ff::av_write_trailer(self.0);
            }
            if !(*self.0).pb.is_null() {
                ff::avio_closep(&mut (*self.0).pb);
            }
            ff::avformat_free_context(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_made_hidden_beside_the_file() {
        assert_eq!(part(Path::new("/c/rec/video.mp4")), PathBuf::from("/c/rec/.video.mp4.plain"));
    }

    #[test]
    fn a_file_that_is_no_video_stays_and_leaves_nothing_beside_it() {
        let dir = std::env::temp_dir().join(format!("nova-recd-plain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("video.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        assert!(remux(&path.to_string_lossy()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"not a video", "the file stays as it was");
        assert!(!part(&path).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The top-level boxes of an MP4, by name.
    fn boxes(bytes: &[u8]) -> Vec<String> {
        let (mut at, mut names) = (0, Vec::new());
        while at + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            names.push(String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned());
            if size < 8 {
                break;
            }
            at += size;
        }
        names
    }

    /// A fragmented HEVC file as the recorder wrote it before (`hev1`, no
    /// length up front) comes out plain, `hvc1`, its index first. Needs the
    /// `ffmpeg` program with libx265 to make one; without it, skipped.
    #[test]
    fn a_fragmented_hevc_recording_becomes_one_quicktime_opens() {
        let dir = std::env::temp_dir().join(format!("nova-recd-plain-hevc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("video.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=30", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
            .args(["-t", "1", "-c:v", "libx265", "-tag:v", "hev1", "-c:a", "aac", "-movflags", "frag_keyframe+empty_moov+default_base_moof"])
            .arg(&path)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("skipped: no ffmpeg with libx265 to make a recording");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let before = std::fs::read(&path).unwrap();
        assert!(boxes(&before).iter().any(|b| b == "moof"), "made fragmented: {:?}", boxes(&before));
        assert!(before.windows(4).any(|w| w == b"hev1"), "made as the recorder did");
        let bytes = remux(&path.to_string_lossy()).unwrap();
        let after = std::fs::read(&path).unwrap();
        assert_eq!(bytes, after.len() as u64);
        let top = boxes(&after);
        assert!(!top.iter().any(|b| b == "moof"), "no fragments left: {top:?}");
        let (moov, mdat) = (top.iter().position(|b| b == "moov").unwrap(), top.iter().position(|b| b == "mdat").unwrap());
        assert!(moov < mdat, "the index comes first: {top:?}");
        let has = |tag: &[u8]| after.windows(4).any(|w| w == tag);
        assert!(has(b"hvc1") && !has(b"hev1"), "tagged as QuickTime wants it");
        assert!(has(b"mp4a"), "the sound is kept");
        assert!(!part(&path).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
