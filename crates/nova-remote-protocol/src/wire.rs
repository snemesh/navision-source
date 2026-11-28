// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How messages are framed. On a reliable channel (a QUIC stream) each
//! message is a little-endian `u32` length and that many bytes of CBOR; a
//! datagram carries one CBOR message and no length. Sans-IO: [`Frames`]
//! is fed bytes as the stream gives them and returns whole messages, so
//! the same code serves the server, the client and the tests.

use serde::de::DeserializeOwned;
use serde::Serialize;

/// The longest frame either side accepts. The biggest message is a batch
/// of window tiles, which the server cuts at [`crate::surface::BATCH_BYTES`];
/// the limit is four times that, so that a peer that sends a broken length
/// cannot make the other side allocate gigabytes. A frame over it ends the
/// stream: after a wrong length the next frame's start is unknown.
pub const MAX_FRAME: usize = 16 << 20;

/// Bytes of the length in front of every frame.
const LEN: usize = 4;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The stream announced (or a sender tried to write) a frame over
    /// [`MAX_FRAME`]: the stream cannot go on.
    #[error("frame of {0} bytes is over the limit of {MAX_FRAME}")]
    TooLong(usize),
    /// Well-formed CBOR this side cannot read as the expected message: a
    /// kind or a shape from a newer peer. The frame is skipped and the
    /// stream goes on.
    #[error("message this side does not know: {0}")]
    Unknown(String),
    /// Not CBOR at all. The frame is skipped and the stream goes on, since
    /// its length was right; a peer that keeps sending these is broken.
    #[error("malformed message: {0}")]
    Malformed(String),
}

impl Error {
    /// Whether the stream (or datagram flow) can go on after this error.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Error::TooLong(_))
    }
}

/// `msg` as CBOR, with nothing around it: the body of a frame or a whole
/// datagram.
pub fn encode<T: Serialize>(msg: &T) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    ciborium::into_writer(msg, &mut out).map_err(|e| Error::Malformed(e.to_string()))?;
    Ok(out)
}

/// `msg` as a frame of a reliable channel: its length, then its CBOR.
pub fn frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, Error> {
    let mut out = vec![0; LEN];
    ciborium::into_writer(msg, &mut out).map_err(|e| Error::Malformed(e.to_string()))?;
    let body = out.len() - LEN;
    if body > MAX_FRAME {
        return Err(Error::TooLong(body));
    }
    out[..LEN].copy_from_slice(&(body as u32).to_le_bytes());
    Ok(out)
}

/// One message from its CBOR: a datagram, or the body of a frame.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    ciborium::from_reader(bytes).map_err(|e| match e {
        ciborium::de::Error::Semantic(_, what) => Error::Unknown(what),
        ciborium::de::Error::RecursionLimitExceeded => Error::Malformed("nested too deep".into()),
        other => Error::Malformed(other.to_string()),
    })
}

/// The receiving end of a reliable channel: bytes in, messages out.
///
/// It holds at most one frame that has not fully arrived plus what came
/// after it in the same read, and refuses a length over [`MAX_FRAME`]
/// before buffering its body.
#[derive(Debug, Default)]
pub struct Frames {
    buf: Vec<u8>,
    /// Where the next frame starts in `buf`: whole frames are read off the
    /// front without moving the rest every time.
    start: usize,
    broken: Option<usize>,
}

impl Frames {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes as they came off the stream, in any pieces.
    pub fn push(&mut self, bytes: &[u8]) {
        if self.broken.is_some() {
            return;
        }
        if self.start > 0 && self.start >= self.buf.len() / 2 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole message, if it has arrived. `Some(Err)` with a
    /// non-fatal error means that frame was skipped: call again for the
    /// next one. After a fatal error the stream is over and every call
    /// returns it again.
    pub fn read<T: DeserializeOwned>(&mut self) -> Option<Result<T, Error>> {
        if let Some(len) = self.broken {
            return Some(Err(Error::TooLong(len)));
        }
        let rest = &self.buf[self.start..];
        let head: [u8; LEN] = rest.get(..LEN)?.try_into().ok()?;
        let len = u32::from_le_bytes(head) as usize;
        if len > MAX_FRAME {
            self.broken = Some(len);
            self.buf = Vec::new();
            self.start = 0;
            return Some(Err(Error::TooLong(len)));
        }
        let body = rest.get(LEN..LEN + len)?;
        let msg = decode(body);
        self.start += LEN + len;
        Some(msg)
    }

    /// Bytes received that are not a whole frame yet.
    pub fn pending(&self) -> usize {
        self.buf.len() - self.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct Old {
        a: u32,
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct New {
        a: u32,
        #[serde(default)]
        b: String,
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum OldKind {
        Ping,
        Say(String),
    }

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum NewKind {
        Ping,
        Say(String),
        Wave { hand: u8 },
    }

    #[test]
    fn frames_arrive_in_any_pieces() {
        let mut bytes = frame(&Old { a: 1 }).unwrap();
        bytes.extend(frame(&Old { a: 2 }).unwrap());
        bytes.extend(frame(&Old { a: 3 }).unwrap());
        let mut frames = Frames::new();
        let mut got = Vec::new();
        for byte in bytes {
            frames.push(&[byte]);
            while let Some(msg) = frames.read::<Old>() {
                got.push(msg.unwrap().a);
            }
        }
        assert_eq!(got, [1, 2, 3]);
        assert_eq!(frames.pending(), 0);
    }

    #[test]
    fn a_new_field_is_ignored_by_an_old_reader_and_defaulted_for_a_new_one() {
        let mut frames = Frames::new();
        frames.push(&frame(&New { a: 5, b: "x".into() }).unwrap());
        frames.push(&frame(&Old { a: 6 }).unwrap());
        assert_eq!(frames.read::<Old>(), Some(Ok(Old { a: 5 })));
        assert_eq!(frames.read::<New>(), Some(Ok(New { a: 6, b: String::new() })));
    }

    #[test]
    fn a_kind_from_a_newer_peer_is_skipped_and_the_stream_goes_on() {
        let mut frames = Frames::new();
        frames.push(&frame(&NewKind::Wave { hand: 1 }).unwrap());
        frames.push(&frame(&NewKind::Say("hi".into())).unwrap());
        let first = frames.read::<OldKind>().unwrap();
        assert!(matches!(first, Err(Error::Unknown(_))), "{first:?}");
        assert!(!first.unwrap_err().is_fatal());
        assert_eq!(frames.read::<OldKind>(), Some(Ok(OldKind::Say("hi".into()))));
    }

    #[test]
    fn garbage_in_a_frame_skips_only_that_frame() {
        let mut frames = Frames::new();
        let junk = [0xff_u8, 0xff, 0xff];
        frames.push(&(junk.len() as u32).to_le_bytes());
        frames.push(&junk);
        frames.push(&frame(&OldKind::Ping).unwrap());
        let skipped = frames.read::<OldKind>().unwrap().unwrap_err();
        assert!(!skipped.is_fatal(), "{skipped:?}");
        assert_eq!(frames.read::<OldKind>(), Some(Ok(OldKind::Ping)));
    }

    #[test]
    fn an_oversized_length_ends_the_stream_before_its_body_is_buffered() {
        let mut frames = Frames::new();
        frames.push(&((MAX_FRAME + 1) as u32).to_le_bytes());
        assert_eq!(frames.read::<Old>(), Some(Err(Error::TooLong(MAX_FRAME + 1))));
        frames.push(&frame(&Old { a: 1 }).unwrap());
        assert_eq!(frames.pending(), 0, "nothing is buffered after the stream broke");
        assert!(frames.read::<Old>().unwrap().unwrap_err().is_fatal());
    }

    #[test]
    fn a_sender_cannot_write_a_frame_the_receiver_would_refuse() {
        let big = serde_bytes::ByteBuf::from(vec![0_u8; MAX_FRAME + 1]);
        assert!(matches!(frame(&big), Err(Error::TooLong(_))));
    }

    #[test]
    fn a_datagram_is_bare_cbor() {
        let bytes = encode(&OldKind::Say("x".into())).unwrap();
        assert_eq!(decode::<OldKind>(&bytes), Ok(OldKind::Say("x".into())));
        assert_eq!(&frame(&OldKind::Say("x".into())).unwrap()[LEN..], &bytes[..]);
    }

    #[test]
    fn read_frames_do_not_pile_up_in_the_buffer() {
        let mut frames = Frames::new();
        let one = frame(&Old { a: 7 }).unwrap();
        for _ in 0..10_000 {
            frames.push(&one);
            assert_eq!(frames.read::<Old>(), Some(Ok(Old { a: 7 })));
        }
        assert!(frames.buf.len() <= 2 * one.len(), "{}", frames.buf.len());
    }
}
