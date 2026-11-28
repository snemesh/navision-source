// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The channels of one connection. Each reliable channel is a QUIC stream
//! of its own, so that a lost packet or a burst on one (a big window
//! redrawing) does not hold up another (a key press); pointer motion goes
//! in datagrams. Every stream starts with a [`StreamHead`] frame, written
//! by the side that opens it, naming its channel.
//!
//! | Channel | QUIC | Opened by | Server → client | Client → server |
//! |---|---|---|---|---|
//! | `Control` | bi, the first stream | client | `hello::Answer`, `control::ServerControl` | `hello::Hello`, `control::ClientControl` |
//! | `Input` | uni | client | — | `input::Input` |
//! | `Pointer` | datagrams | — | — | `input::PointerMotion` |
//! | `Model` | bi | server | `scene::ToClient` | `scene::ToServer` |
//! | `Surface(id)` | bi, one per window | server | `surface::ToClient` | `surface::ToServer` |
//! | `Blobs` | bi | server | `blob::Blob` | `blob::Want` |
//! | `Audio` | uni | server | `audio::ToClient` | — |

use crate::surface::SurfaceId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Channel {
    /// Handshake, screens, goodbye: [`crate::hello`], [`crate::control`].
    Control,
    /// Keys, buttons, scrolling: [`crate::input::Input`].
    Input,
    /// Pointer motion: datagrams of [`crate::input::PointerMotion`].
    Pointer,
    /// The interface's state the client draws from.
    Model,
    /// Icons, fonts, pictures by hash: [`crate::blob`].
    Blobs,
    /// One foreign window's pixels: [`crate::surface`].
    Surface(SurfaceId),
    /// The server's sound: [`crate::audio`].
    Audio,
}

impl Channel {
    /// Whether it is a stream (and not datagrams).
    pub fn reliable(self) -> bool {
        !matches!(self, Channel::Pointer)
    }

    /// The stream's priority on a shared link, higher first: what the
    /// person does goes before what they see, the interface before sound
    /// (QUIC priority is strict, so sound above it would freeze the whole
    /// interface on a slow network), sound before windows' pixels (a late
    /// chunk is a click, a late frame only a stutter), and pictures last
    /// (the interface draws without them and fills them in).
    pub fn priority(self) -> i32 {
        match self {
            Channel::Input => 40,
            Channel::Pointer => 40,
            Channel::Control => 30,
            Channel::Model => 20,
            Channel::Audio => 15,
            Channel::Surface(_) => 10,
            Channel::Blobs => 0,
        }
    }
}

/// The first frame of every stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHead {
    pub channel: Channel,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn input_goes_before_pixels() {
        assert!(Channel::Input.priority() > Channel::Model.priority());
        assert!(Channel::Model.priority() > Channel::Surface(SurfaceId(1)).priority());
        assert!(Channel::Surface(SurfaceId(1)).priority() > Channel::Blobs.priority());
        assert!(!Channel::Pointer.reliable());
        assert!(Channel::Input.reliable());
    }

    #[test]
    fn sound_goes_below_the_interface_and_above_pixels() {
        // QUIC priority is strict: sound above Model would freeze the whole
        // interface on a slow network, so it sits between Model and windows.
        assert!(Channel::Model.priority() > Channel::Audio.priority());
        assert!(Channel::Audio.priority() > Channel::Surface(SurfaceId(1)).priority());
        assert!(Channel::Audio.priority() > Channel::Blobs.priority());
        assert!(Channel::Audio.reliable(), "sound is a stream, not datagrams");
    }

    #[test]
    fn a_stream_says_what_it_carries() {
        let mut frames = wire::Frames::new();
        let head = StreamHead { channel: Channel::Surface(SurfaceId(42)) };
        frames.push(&wire::frame(&head).unwrap());
        assert_eq!(frames.read::<StreamHead>(), Some(Ok(head)));
    }

    #[test]
    fn a_sound_stream_says_what_it_carries() {
        let mut frames = wire::Frames::new();
        let head = StreamHead { channel: Channel::Audio };
        frames.push(&wire::frame(&head).unwrap());
        assert_eq!(frames.read::<StreamHead>(), Some(Ok(head)));
        assert!(frames.read::<StreamHead>().is_none());
    }
}
