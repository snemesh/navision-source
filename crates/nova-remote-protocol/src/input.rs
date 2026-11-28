// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Input from the client's keyboard, mouse and trackpad, in the server's
//! terms: Linux evdev codes for keys and buttons (the client's platform
//! adapter maps its own codes to them) and, for positions, logical points
//! of the client's layout: its screens side by side from (0, 0), left to
//! right in the order `Hello` names them (the server puts a point on the
//! monitor of the screen it falls in). The server's keymap turns key codes
//! into symbols, as for a keyboard plugged into it.
//!
//! Keys, buttons and scrolling go on the reliable input channel in order.
//! Pointer motion goes in datagrams ([`PointerMotion`]): a lost one is
//! replaced by the next, and an old one that arrives late is dropped by its
//! sequence number. A button carries the pointer's position itself, so a
//! click lands where it was made even if the motion before it was lost.

use serde::{Deserialize, Serialize};

/// A key by its Linux evdev code (`KEY_A` = 30, `KEY_LEFTMETA` = 125).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key(pub u32);

/// Mouse buttons by evdev code.
pub mod button {
    pub const LEFT: u32 = 0x110;
    pub const RIGHT: u32 = 0x111;
    pub const MIDDLE: u32 = 0x112;
    pub const BACK: u32 = 0x116;
    pub const FORWARD: u32 = 0x115;
}

/// What the person did, on the reliable input channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Key {
        key: Key,
        pressed: bool,
        /// Milliseconds of the client's clock since the connection started.
        time: u32,
    },
    Button {
        /// Evdev code ([`button`]).
        button: u32,
        pressed: bool,
        /// Where the pointer was, in logical points of the client's layout.
        x: f64,
        y: f64,
        time: u32,
    },
    Scroll {
        axis: Axis,
        /// Logical points; positive is down or right.
        amount: f64,
        /// Notches of a wheel in 1/120ths, 0 for a trackpad.
        #[serde(default)]
        v120: i32,
        source: ScrollSource,
        /// The fingers left the trackpad: kinetic scrolling may start.
        #[serde(default)]
        stop: bool,
        time: u32,
    },
    /// All keys and buttons released: the client's window lost focus, so
    /// keys held there must not stay down on the server.
    ReleaseAll,
    /// The client scrolled the app's list `key` of window `surface` to
    /// `offset`; `serial` grows by one per `ScrollAt` of the list.
    ScrollAt {
        surface: crate::surface::SurfaceId,
        key: String,
        offset: f32,
        serial: u32,
        /// The `AppFrame.serial` of the frame whose `Scroll` hint the
        /// client scrolled the list from (T38c): the daemon passes the
        /// program the number of its own frame (`Scrolled.frame`), and the
        /// program drops a scroll begun before it put the list elsewhere
        /// itself. 0 from an older client: not known.
        #[serde(default)]
        frame: u64,
    },
    /// The client's strip of desktops on screen `screen` let go toward
    /// desktop `to`, from where it stood (`origin`, in desktops).
    Desk { screen: String, to: u32, origin: f32 },
    /// The area the client's screenshot overlay let go of on screen
    /// `screen` (`scene::local::Part::Shot`), in its logical points: the
    /// client leads the selection under its own pointer, the server takes it.
    ShotArea { screen: String, area: nova_anim::RectF },
    /// The language the client's own keyboard types in now (ISO 639-1:
    /// «ru», «en»), as it connects, as its window comes to the front and
    /// as the person switches it there: the client's system keeps the
    /// switch's shortcut (⌘Space on a Mac), so the server's never hears
    /// it. The server takes the user's layout of that language, if they
    /// have one. An older server skips it and keeps its own layout.
    Language { lang: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollSource {
    Wheel,
    Finger,
    Continuous,
}

/// Pointer motion, one per datagram.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointerMotion {
    /// Grows by one with every motion the client sends.
    pub seq: u32,
    pub x: f64,
    pub y: f64,
    pub time: u32,
}

/// The receiving end of pointer datagrams: which ones still matter.
#[derive(Debug, Default)]
pub struct Motions {
    last: Option<u32>,
}

impl Motions {
    /// Whether `motion` is newer than the last one taken (and takes it): a
    /// datagram overtaken by a later one is stale. Sequence numbers wrap,
    /// so "newer" is the nearer way round.
    pub fn take(&mut self, motion: &PointerMotion) -> bool {
        let newer = match self.last {
            None => true,
            Some(last) => {
                let ahead = motion.seq.wrapping_sub(last);
                ahead != 0 && ahead < u32::MAX / 2
            }
        };
        if newer {
            self.last = Some(motion.seq);
        }
        newer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    fn at(seq: u32) -> PointerMotion {
        PointerMotion { seq, x: 1.0, y: 2.0, time: 0 }
    }

    #[test]
    fn late_motion_is_dropped() {
        let mut motions = Motions::default();
        assert!(motions.take(&at(1)));
        assert!(motions.take(&at(3)));
        assert!(!motions.take(&at(2)), "overtaken by 3");
        assert!(!motions.take(&at(3)), "a duplicate");
        assert!(motions.take(&at(4)));
    }

    #[test]
    fn sequence_numbers_wrap() {
        let mut motions = Motions::default();
        assert!(motions.take(&at(u32::MAX - 1)));
        assert!(motions.take(&at(u32::MAX)));
        assert!(motions.take(&at(0)));
        assert!(motions.take(&at(1)));
        assert!(!motions.take(&at(u32::MAX)));
    }

    #[test]
    fn input_crosses_the_wire() {
        let all = [
            Input::Key { key: Key(30), pressed: true, time: 5 },
            Input::Button { button: button::LEFT, pressed: false, x: 10.5, y: 20.25, time: 6 },
            Input::Scroll { axis: Axis::Vertical, amount: -3.5, v120: 0, source: ScrollSource::Finger, stop: true, time: 7 },
            Input::ReleaseAll,
        ];
        for input in all {
            let back: Input = wire::decode(&wire::encode(&input).unwrap()).unwrap();
            assert_eq!(back, input);
        }
    }

    #[test]
    fn a_motion_datagram_is_small() {
        let bytes = wire::encode(&PointerMotion { seq: 123_456, x: 1919.5, y: 1079.25, time: 4_000_000 }).unwrap();
        assert!(bytes.len() <= 48, "{} bytes", bytes.len());
    }

    // T9: the client's own scroll of an app's list (`Input::ScrollAt`) and
    // its own strip of desktops (`Input::Desk`). Written through a mirror
    // of the newer `Input`, so that these tests are the same before and
    // after the variants are added.

    use crate::surface::SurfaceId;
    use crate::wire::{frame, Frames};

    /// `Input` of a build with the new kinds (only some of the old ones).
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum InputWithA {
        Key { key: Key, pressed: bool, time: u32 },
        /// The client scrolled the app's list `key` of window `surface`
        /// to `offset`; `serial` grows by one per `ScrollAt` of the list.
        ScrollAt { surface: SurfaceId, key: String, offset: f32, serial: u32 },
        /// The client's strip of desktops on screen `screen` let go
        /// toward desktop `to`, from where it stood (`origin`, in desktops).
        Desk { screen: String, to: u32, origin: f32 },
    }

    /// `Input` of a build before them (part of it).
    #[derive(Debug, PartialEq, Deserialize)]
    enum InputBeforeA {
        Key { key: Key, pressed: bool, time: u32 },
    }

    fn scroll_at() -> InputWithA {
        InputWithA::ScrollAt { surface: SurfaceId(12), key: "files".into(), offset: 1234.5, serial: 8 }
    }

    fn desk() -> InputWithA {
        InputWithA::Desk { screen: "built-in".into(), to: 2, origin: 1.25 }
    }

    #[test]
    fn scroll_at_and_desk_cross_the_wire() {
        for sent in [scroll_at(), desk()] {
            let input: Input = wire::decode(&wire::encode(&sent).unwrap()).unwrap_or_else(|e| panic!("this build reads {sent:?}: {e}"));
            let back: InputWithA = wire::decode(&wire::encode(&input).unwrap()).unwrap_or_else(|e| panic!("{input:?} goes on as it came: {e}"));
            assert_eq!(back, sent);
        }
    }

    // T38c (2): `ScrollAt` says the frame the client scrolled the list
    // from, so a scroll begun before the program put the list elsewhere
    // itself (another section of Settings, its page at the top) is told
    // from one begun after.

    /// `Input::ScrollAt` of a build before T38c.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum ScrollAtBefore {
        ScrollAt { surface: SurfaceId, key: String, offset: f32, serial: u32 },
    }

    #[test]
    fn scroll_at_says_the_frame_it_scrolled_from() {
        let sent = Input::ScrollAt { surface: SurfaceId(12), key: "page".into(), offset: 640.0, serial: 9, frame: u64::from(u32::MAX) + 3 };
        let read: Input = wire::decode(&wire::encode(&sent).unwrap()).unwrap();
        assert_eq!(read, sent, "the frame goes and comes back, a whole AppFrame.serial (u64)");
        let old = wire::encode(&ScrollAtBefore::ScrollAt { surface: SurfaceId(12), key: "page".into(), offset: 640.0, serial: 9 }).unwrap();
        let read: Input = wire::decode(&old).unwrap_or_else(|e| panic!("this build reads an older client's ScrollAt: {e}"));
        assert_eq!(read, Input::ScrollAt { surface: SurfaceId(12), key: "page".into(), offset: 640.0, serial: 9, frame: 0 }, "an older client's: frame 0, not known");
        let back: ScrollAtBefore = wire::decode(&wire::encode(&sent).unwrap()).unwrap_or_else(|e| panic!("an older server reads the new ScrollAt: {e}"));
        assert_eq!(back, ScrollAtBefore::ScrollAt { surface: SurfaceId(12), key: "page".into(), offset: 640.0, serial: 9 });
    }

    #[test]
    fn an_older_server_skips_scroll_at_and_desk_and_reads_the_key_after() {
        let mut frames = Frames::new();
        frames.push(&frame(&scroll_at()).unwrap());
        frames.push(&frame(&desk()).unwrap());
        frames.push(&frame(&InputWithA::Key { key: Key(30), pressed: true, time: 4 }).unwrap());
        for _ in 0..2 {
            let skipped = frames.read::<InputBeforeA>().unwrap();
            assert!(matches!(skipped, Err(wire::Error::Unknown(_))), "{skipped:?}");
            assert!(!skipped.unwrap_err().is_fatal());
        }
        assert_eq!(frames.read::<InputBeforeA>(), Some(Ok(InputBeforeA::Key { key: Key(30), pressed: true, time: 4 })));
    }

    // The language the client types in (`Input::Language`), through a
    // mirror of the newer `Input` as above.

    /// `Input` of a build with the client's language.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum InputWithLanguage {
        Key { key: Key, pressed: bool, time: u32 },
        /// The language the client's keyboard types in now.
        Language { lang: String },
    }

    #[test]
    fn language_crosses_the_wire() {
        let sent = InputWithLanguage::Language { lang: "ru".into() };
        let input: Input = wire::decode(&wire::encode(&sent).unwrap()).unwrap_or_else(|e| panic!("this build reads {sent:?}: {e}"));
        assert_eq!(input, Input::Language { lang: "ru".into() });
        let back: InputWithLanguage = wire::decode(&wire::encode(&input).unwrap()).unwrap();
        assert_eq!(back, sent, "it goes on as it came");
    }

    #[test]
    fn an_older_server_skips_language_and_reads_the_key_after() {
        let mut frames = Frames::new();
        frames.push(&frame(&InputWithLanguage::Language { lang: "ru".into() }).unwrap());
        frames.push(&frame(&InputWithLanguage::Key { key: Key(30), pressed: true, time: 4 }).unwrap());
        let skipped = frames.read::<InputBeforeA>().unwrap();
        assert!(matches!(skipped, Err(wire::Error::Unknown(_))), "{skipped:?}");
        assert!(!skipped.unwrap_err().is_fatal(), "the input channel goes on");
        assert_eq!(frames.read::<InputBeforeA>(), Some(Ok(InputBeforeA::Key { key: Key(30), pressed: true, time: 4 })));
    }

    #[test]
    fn an_older_client_is_read_as_before() {
        // A build before `Language` sends only what it sent: this one reads it.
        let old = InputWithA::Key { key: Key(30), pressed: false, time: 9 };
        let input: Input = wire::decode(&wire::encode(&old).unwrap()).unwrap();
        assert_eq!(input, Input::Key { key: Key(30), pressed: false, time: 9 });
    }
}
