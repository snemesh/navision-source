// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The little of FFmpeg's C API the encoder needs, made safe at its edges:
//! errors as text, owned references that free themselves.

use ffmpeg_sys_next as ff;
use std::ffi::{c_int, CStr, CString};

/// An FFmpeg error code as text: `"what: Function not implemented"`.
pub fn error(what: &str, code: c_int) -> String {
    let mut buf = [0 as std::ffi::c_char; 256];
    // SAFETY: av_strerror writes at most the given length, NUL included.
    unsafe { ff::av_strerror(code, buf.as_mut_ptr(), buf.len()) };
    // SAFETY: written NUL-terminated above (or zeroed).
    let text = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
    format!("{what}: {text}")
}

/// `code` as a result: negative is an error of `what`.
pub fn check(what: &str, code: c_int) -> Result<c_int, String> {
    if code < 0 { Err(error(what, code)) } else { Ok(code) }
}

/// Whether `code` says "nothing now, feed more" (or "all done").
pub fn again(code: c_int) -> bool {
    code == ff::AVERROR(libc::EAGAIN) || code == ff::AVERROR_EOF
}

pub fn cstring(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| format!("{s:?} has a NUL in it"))
}

/// A reference to an `AVBufferRef`, unreferenced when dropped.
pub struct Buf(pub *mut ff::AVBufferRef);

impl Buf {
    /// Another reference to the same buffer.
    pub fn share(&self) -> *mut ff::AVBufferRef {
        // SAFETY: self.0 is a live reference.
        unsafe { ff::av_buffer_ref(self.0) }
    }
}

impl Drop for Buf {
    fn drop(&mut self) {
        // SAFETY: av_buffer_unref takes null too and nulls the pointer.
        unsafe { ff::av_buffer_unref(&mut self.0) };
    }
}

/// An `AVFrame`, freed when dropped.
pub struct Frame(pub *mut ff::AVFrame);

impl Frame {
    pub fn new() -> Result<Self, String> {
        // SAFETY: plain allocation.
        let f = unsafe { ff::av_frame_alloc() };
        if f.is_null() { Err("no memory for a frame".into()) } else { Ok(Self(f)) }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: av_frame_free takes the pointer's address and nulls it.
        unsafe { ff::av_frame_free(&mut self.0) };
    }
}

/// An `AVPacket`, freed when dropped.
pub struct Packet(pub *mut ff::AVPacket);

impl Packet {
    pub fn new() -> Result<Self, String> {
        // SAFETY: plain allocation.
        let p = unsafe { ff::av_packet_alloc() };
        if p.is_null() { Err("no memory for a packet".into()) } else { Ok(Self(p)) }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        // SAFETY: as for frames.
        unsafe { ff::av_packet_free(&mut self.0) };
    }
}

/// FFmpeg's pixel format of a DRM fourcc the compositor draws in.
pub fn pixel_format(fourcc: u32) -> Option<ff::AVPixelFormat> {
    let code = |s: &[u8; 4]| u32::from_le_bytes(*s);
    Some(match fourcc {
        f if f == code(b"XR24") => ff::AVPixelFormat::AV_PIX_FMT_BGR0,
        f if f == code(b"AR24") => ff::AVPixelFormat::AV_PIX_FMT_BGRA,
        f if f == code(b"XB24") => ff::AVPixelFormat::AV_PIX_FMT_RGB0,
        f if f == code(b"AB24") => ff::AVPixelFormat::AV_PIX_FMT_RGBA,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_text() {
        let e = error("opening", ff::AVERROR(libc::ENOENT));
        assert!(e.starts_with("opening: ") && e.len() > "opening: ".len(), "{e}");
        assert!(check("x", 0).is_ok() && check("x", -1).is_err());
        assert!(again(ff::AVERROR(libc::EAGAIN)) && !again(0));
    }

    #[test]
    fn the_compositors_formats_are_known() {
        assert_eq!(pixel_format(u32::from_le_bytes(*b"XR24")), Some(ff::AVPixelFormat::AV_PIX_FMT_BGR0));
        assert_eq!(pixel_format(u32::from_le_bytes(*b"NV12")), None);
    }
}
