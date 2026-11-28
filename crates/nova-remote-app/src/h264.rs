// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A region's H.264 stream decoded on the Mac's hardware: a
//! [`FrameDecoder`] on VideoToolbox, one session per key frame, each frame
//! decoded synchronously into BGRA rows (VideoToolbox converts by the
//! SPS's VUI, BT.601 limited range). Off the Mac there is no decoder: every
//! call is an error, and the client does not name H.264 in its `decodes`.

use nova_remote_tiles::FrameDecoder;

/// What every NAL unit has ahead of it in a frame: its length, 4 bytes.
const NAL_LENGTH: usize = 4;

/// `data` checked to be NAL units in AVCC, each with a 4-byte big-endian
/// length ahead and no less than one byte.
fn avcc(data: &[u8]) -> Result<(), String> {
    if data.is_empty() {
        return Err("a frame of no bytes".into());
    }
    let mut rest = data;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<NAL_LENGTH>().ok_or_else(|| format!("{} bytes left, no NAL length", rest.len()))?;
        let len = u32::from_be_bytes(*len) as usize;
        if len == 0 || len > tail.len() {
            return Err(format!("a NAL of {len} bytes, {} left", tail.len()));
        }
        rest = &tail[len..];
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub use mac::VideoToolbox;

/// The first VideoToolbox session of a process takes seconds to open (the
/// system loads its decoder then), the next ones under a millisecond. Done
/// once per process, on a thread of its own at the app's start, so the
/// first video region of a session does not wait for it; a session opened
/// meanwhile waits for this one, no longer.
#[cfg(target_os = "macos")]
pub fn warm() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // The SPS and PPS of `testdata/patches-640x360.h264s`.
        const SPS: [u8; 28] = [
            0x67, 0x42, 0xc0, 0x1e, 0xd9, 0x00, 0xa0, 0x2f, 0xf9, 0x66, 0xa0, 0x40, 0x40, 0xa8, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00,
            0x00, 0x03, 0x01, 0xe0, 0x78, 0xb1, 0x72, 0x40,
        ];
        const PPS: [u8; 6] = [0x68, 0xcb, 0x80, 0x43, 0x2c, 0x80];
        let started = std::time::Instant::now();
        let mut decoder = VideoToolbox::new();
        match decoder.start(&SPS, &PPS, 640, 360) {
            Ok(()) => tracing::debug!(ms = started.elapsed().as_millis() as u64, "remote: VideoToolbox warmed"),
            Err(why) => tracing::debug!(%why, "remote: VideoToolbox not warmed"),
        }
    });
}

/// Off the Mac: no decoder to warm.
#[cfg(not(target_os = "macos"))]
pub fn warm() {}

#[cfg(target_os = "macos")]
mod mac {
    use super::{avcc, FrameDecoder, NAL_LENGTH};
    use objc2_core_foundation::{kCFAllocatorDefault, CFDictionary, CFNumber, CFRetained};
    use objc2_core_media::{
        kCMBlockBufferAssureMemoryNowFlag, CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMTime,
        CMVideoFormatDescriptionCreateFromH264ParameterSets, CMVideoFormatDescriptionGetDimensions,
    };
    use objc2_core_video::{
        kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA, kCVReturnSuccess, CVImageBuffer, CVPixelBufferGetBaseAddress,
        CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };
    use objc2_video_toolbox::{VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord, VTDecompressionSession};
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    /// What the output callback hands back for the frame being decoded.
    struct Slot {
        size: (u32, u32),
        got: Option<Result<Vec<u8>, String>>,
    }

    /// VideoToolbox's decoder: the session of the last key frame, if it opened.
    pub struct VideoToolbox {
        session: Option<CFRetained<VTDecompressionSession>>,
        format: Option<CFRetained<CMFormatDescription>>,
        /// Where the callback writes; boxed, so its address outlives moves of `self`.
        slot: Box<Slot>,
    }

    // SAFETY: the session and the format description are reached only
    // through `&mut self`, one thread at a time; VideoToolbox's sessions and
    // Core Media's objects are not tied to the thread that made them.
    unsafe impl Send for VideoToolbox {}

    impl Default for VideoToolbox {
        fn default() -> Self {
            Self::new()
        }
    }

    impl VideoToolbox {
        pub fn new() -> Self {
            Self { session: None, format: None, slot: Box::new(Slot { size: (0, 0), got: None }) }
        }

        fn close(&mut self) {
            if let Some(session) = self.session.take() {
                // SAFETY: the session is ours and alive; no frame is being decoded.
                unsafe { session.invalidate() };
            }
            self.format = None;
        }
    }

    impl Drop for VideoToolbox {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// The decoded picture as BGRA rows of `size`, or why there is none.
    fn rows(status: i32, image: *mut CVImageBuffer, size: (u32, u32)) -> Result<Vec<u8>, String> {
        if status != 0 {
            return Err(format!("VideoToolbox's output: OSStatus {status}"));
        }
        // SAFETY: VideoToolbox passes a valid image buffer for the callback's
        // time, or null.
        let image = unsafe { image.as_ref() }.ok_or("VideoToolbox gave no picture for the frame")?;
        let (w, h) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image));
        if (w, h) != (size.0 as usize, size.1 as usize) {
            return Err(format!("VideoToolbox gave {w}x{h}, the tile is {}x{}", size.0, size.1));
        }
        let format = CVPixelBufferGetPixelFormatType(image);
        if format != kCVPixelFormatType_32BGRA {
            return Err(format!("VideoToolbox gave pixel format {format:#x}, not 32BGRA"));
        }
        // SAFETY: the buffer is alive for the callback; locked read-only below.
        let locked = unsafe { CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) };
        if locked != kCVReturnSuccess {
            return Err(format!("CVPixelBufferLockBaseAddress: CVReturn {locked}"));
        }
        let (base, stride, row) = (CVPixelBufferGetBaseAddress(image).cast::<u8>(), CVPixelBufferGetBytesPerRow(image), w * 4);
        let out = if base.is_null() || stride < row {
            Err(format!("VideoToolbox's picture has no rows (stride {stride})"))
        } else {
            let mut out = Vec::with_capacity(row * h);
            for y in 0..h {
                // SAFETY: the buffer is locked, `h` rows of `stride` bytes from `base`.
                out.extend_from_slice(unsafe { std::slice::from_raw_parts(base.add(y * stride), row) });
            }
            Ok(out)
        };
        // SAFETY: locked above with the same flags.
        let unlocked = unsafe { CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) };
        if unlocked != kCVReturnSuccess {
            tracing::warn!(unlocked, "remote: CVPixelBufferUnlockBaseAddress failed");
        }
        out
    }

    /// The session's output: the frame's picture into the decoder's slot.
    unsafe extern "C-unwind" fn output(
        refcon: *mut c_void,
        _frame: *mut c_void,
        status: i32,
        _flags: VTDecodeInfoFlags,
        image: *mut CVImageBuffer,
        _pts: CMTime,
        _duration: CMTime,
    ) {
        // SAFETY: `refcon` is the decoder's boxed `Slot`, alive while its
        // session is; `frame` waits for the output before it reads the slot.
        let Some(slot) = (unsafe { refcon.cast::<Slot>().as_mut() }) else { return };
        slot.got = Some(rows(status, image, slot.size));
    }

    impl FrameDecoder for VideoToolbox {
        fn start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String> {
            self.close();
            if sps.first().map(|b| b & 0x1F) != Some(7) || pps.first().map(|b| b & 0x1F) != Some(8) {
                return Err("the key frame's parameter sets are not an SPS and a PPS".into());
            }
            let pointers = [NonNull::from(&sps[0]), NonNull::from(&pps[0])];
            let sizes = [sps.len(), pps.len()];
            let mut format: *const CMFormatDescription = ptr::null();
            // SAFETY: two parameter sets, their pointers and sizes alive for the call.
            let status = unsafe {
                CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    kCFAllocatorDefault,
                    2,
                    NonNull::from(&pointers[0]),
                    NonNull::from(&sizes[0]),
                    NAL_LENGTH as i32,
                    NonNull::from(&mut format),
                )
            };
            let format = match NonNull::new(format.cast_mut()) {
                // SAFETY: a description made by a "Create" call, ours to release.
                Some(format) if status == 0 => unsafe { CFRetained::from_raw(format) },
                _ => return Err(format!("CMVideoFormatDescriptionCreateFromH264ParameterSets: OSStatus {status}")),
            };
            // SAFETY: a video description, made above.
            let named = unsafe { CMVideoFormatDescriptionGetDimensions(&format) };
            if (i64::from(named.width), i64::from(named.height)) != (i64::from(width), i64::from(height)) {
                return Err(format!("the SPS names {}x{}, the tile {width}x{height}", named.width, named.height));
            }
            // SAFETY: a constant CFString of Core Video, set before any code runs.
            let key = unsafe { kCVPixelBufferPixelFormatTypeKey };
            let bgra = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
            let attributes = CFDictionary::from_slices(&[key], &[&*bgra]);
            self.slot.size = (width, height);
            let record = VTDecompressionOutputCallbackRecord {
                decompressionOutputCallback: Some(output),
                decompressionOutputRefCon: ptr::from_mut(&mut *self.slot).cast(),
            };
            let mut session: *mut VTDecompressionSession = ptr::null_mut();
            // SAFETY: the description and the attributes are alive for the call;
            // the callback's refcon is the boxed slot, which outlives the session.
            let status = unsafe {
                VTDecompressionSession::create(None, &format, None, Some(attributes.as_opaque()), &record, NonNull::from(&mut session))
            };
            let session = match NonNull::new(session) {
                // SAFETY: a session made by a "Create" call, ours to release.
                Some(session) if status == 0 => unsafe { CFRetained::from_raw(session) },
                _ => return Err(format!("VTDecompressionSessionCreate: OSStatus {status}")),
            };
            self.session = Some(session);
            self.format = Some(format);
            Ok(())
        }

        fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
            let (Some(session), Some(format)) = (&self.session, &self.format) else {
                return Err("no session: no key frame opened one before this frame".into());
            };
            avcc(data)?;
            let mut block: *mut CMBlockBuffer = ptr::null_mut();
            // SAFETY: Core Media allocates the block of `data.len()` bytes itself.
            let status = unsafe {
                CMBlockBuffer::create_with_memory_block(
                    None,
                    ptr::null_mut(),
                    data.len(),
                    None,
                    ptr::null(),
                    0,
                    data.len(),
                    kCMBlockBufferAssureMemoryNowFlag,
                    NonNull::from(&mut block),
                )
            };
            let block = match NonNull::new(block) {
                // SAFETY: a block made by a "Create" call, ours to release.
                Some(block) if status == 0 => unsafe { CFRetained::from_raw(block) },
                _ => return Err(format!("CMBlockBufferCreateWithMemoryBlock: OSStatus {status}")),
            };
            // SAFETY: `data` is `data.len()` bytes, the block as long.
            let status = unsafe { CMBlockBuffer::replace_data_bytes(NonNull::from(&data[0]).cast(), &block, 0, data.len()) };
            if status != 0 {
                return Err(format!("CMBlockBufferReplaceDataBytes: OSStatus {status}"));
            }
            let size = data.len();
            let mut sample: *mut CMSampleBuffer = ptr::null_mut();
            // SAFETY: one sample of `size` bytes, no timing; all alive for the call.
            let status = unsafe {
                CMSampleBuffer::create_ready(None, Some(&block), Some(format), 1, 0, ptr::null(), 1, &size, NonNull::from(&mut sample))
            };
            let sample = match NonNull::new(sample) {
                // SAFETY: a sample made by a "Create" call, ours to release.
                Some(sample) if status == 0 => unsafe { CFRetained::from_raw(sample) },
                _ => return Err(format!("CMSampleBufferCreateReady: OSStatus {status}")),
            };
            self.slot.got = None;
            // Both flags clear (no asynchronous decompression, no temporal
            // processing): the output comes before the call returns.
            // SAFETY: the sample is alive; the callback writes the boxed slot.
            let status = unsafe { session.decode_frame(&sample, VTDecodeFrameFlags::empty(), ptr::null_mut(), ptr::null_mut()) };
            // SAFETY: the session is alive; it waits for an output still to come.
            let waited = unsafe { session.wait_for_asynchronous_frames() };
            if status != 0 {
                return Err(format!("VTDecompressionSessionDecodeFrame: OSStatus {status}"));
            }
            match self.slot.got.take() {
                Some(got) => got,
                None if waited != 0 => Err(format!("VTDecompressionSessionWaitForAsynchronousFrames: OSStatus {waited}")),
                None => Err("VideoToolbox gave no picture for the frame".into()),
            }
        }
    }
}

/// Off the Mac: no H.264 decoder, every frame refused.
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct VideoToolbox;

#[cfg(not(target_os = "macos"))]
impl VideoToolbox {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_os = "macos"))]
impl FrameDecoder for VideoToolbox {
    fn start(&mut self, _: &[u8], _: &[u8], _: u32, _: u32) -> Result<(), String> {
        Err("no H.264 decoder off the Mac".into())
    }

    fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        avcc(data)?;
        Err("no H.264 decoder off the Mac".into())
    }
}
