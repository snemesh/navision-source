// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's hands over the socket: the gesture types of `nova-motion`
//! that [`crate::Request::Gesture`] carries, and the defaults of
//! [`crate::Request::WaitSettled`]. Clients get the types from here and
//! need no dependency of their own.

pub use nova_motion::{Button, Gesture, Pace, Point, Size};

/// How long the screen must stay still to count as settled.
pub const DEFAULT_QUIET_MS: u64 = 400;
/// How long a [`crate::Request::WaitSettled`] waits at most.
pub const DEFAULT_SETTLE_TIMEOUT_MS: u64 = 10_000;

/// A key of the headless backend's virtual keyboard
/// ([`crate::Request::Keyboard`]): an evdev code pressed and let go, or
/// with `down` only pressed (`true`) or only let go (`false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyStep {
    pub code: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<bool>,
}

pub(crate) fn default_quiet_ms() -> u64 {
    DEFAULT_QUIET_MS
}

pub(crate) fn default_settle_timeout_ms() -> u64 {
    DEFAULT_SETTLE_TIMEOUT_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{to_line, Message, Request};

    fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
        let back: T = serde_json::from_slice(&to_line(&value)).unwrap();
        assert_eq!(back, value);
    }

    #[test]
    fn hands_round_trip() {
        for req in [
            Request::Gesture { gesture: Gesture::Click { at: Point::new(10.0, 20.5), target: Size::new(80.0, 24.0), button: Button::Right, count: 2 }, pace: Pace::Fast, profile: Some("elderly".into()), seed: Some(7) },
            Request::Gesture { gesture: Gesture::Type { text: "Привет, world\n".into() }, pace: Pace::Human, profile: None, seed: None },
            Request::Gesture { gesture: Gesture::Keys { combo: "ctrl+shift+t".into() }, pace: Pace::Instant, profile: None, seed: None },
            Request::Gesture { gesture: Gesture::Scroll { at: Point::new(1.0, 2.0), dx: 0, dy: 3, smooth: true }, pace: Pace::Human, profile: None, seed: Some(1) },
            Request::Gesture { gesture: Gesture::Drag { from: Point::new(1.0, 2.0), to: Point::new(3.0, 4.0), button: Button::Left }, pace: Pace::Human, profile: None, seed: None },
            Request::Gesture { gesture: Gesture::Swipe { fingers: 3, dx: -400.0, dy: 0.0, flick: true, ms: None }, pace: Pace::Human, profile: None, seed: None },
            Request::WaitSettled { quiet_ms: 250, timeout_ms: 3000, own: false, window: None, area: None, min_px: None },
            Request::WaitSettled { quiet_ms: 60, timeout_ms: 3000, own: true, window: None, area: None, min_px: None },
            Request::WaitSettled { quiet_ms: 400, timeout_ms: 3000, own: false, window: Some(7), area: None, min_px: None },
            Request::WaitSettled { quiet_ms: 400, timeout_ms: 3000, own: false, window: None, area: Some(crate::Frame { x: 10.0, y: 20.0, w: 300.0, h: 200.0 }), min_px: Some(2500) },
            Request::PointerPosition,
        ] {
            round_trip(req);
        }
        round_trip(Message::Gesture { completed: true, interrupted: None, pointer: (100.5, 200.0) });
        round_trip(Message::Gesture { completed: false, interrupted: Some("the user took over".into()), pointer: (1.0, 2.0) });
        round_trip(Message::Settled { settled: false, waited_ms: 10_000, changing: None });
        round_trip(Message::Settled { settled: false, waited_ms: 10_000, changing: Some("moving Launch".into()) });
        // An older compositor's reply has no `changing`.
        let old: Message = serde_json::from_str(r#"{"kind":"settled","settled":true,"waited_ms":400}"#).unwrap();
        assert_eq!(old, Message::Settled { settled: true, waited_ms: 400, changing: None });
        round_trip(Message::PointerPosition { x: 3.0, y: 4.0, output: "HDMI-A-1".into() });
    }

    /// Scripts and agents write these by hand: what may be left out.
    #[test]
    fn hands_wire_spelling() {
        let req: Request = serde_json::from_str(r#"{"op":"gesture","gesture":{"kind":"move","to":{"x":5,"y":6}}}"#).unwrap();
        assert_eq!(req, Request::Gesture { gesture: Gesture::Move { to: Point::new(5.0, 6.0), target: Size::POINT }, pace: Pace::Human, profile: None, seed: None });
        let req: Request = serde_json::from_str(r#"{"op":"wait_settled"}"#).unwrap();
        assert_eq!(req, Request::WaitSettled { quiet_ms: DEFAULT_QUIET_MS, timeout_ms: DEFAULT_SETTLE_TIMEOUT_MS, own: false, window: None, area: None, min_px: None });
        let req: Request = serde_json::from_str(r#"{"op":"pointer_position"}"#).unwrap();
        assert_eq!(req, Request::PointerPosition);
        assert_eq!(
            String::from_utf8(to_line(&Message::Gesture { completed: true, interrupted: None, pointer: (1.0, 2.0) })).unwrap(),
            "{\"kind\":\"gesture\",\"completed\":true,\"pointer\":[1.0,2.0]}\n"
        );
        let msg: Message = serde_json::from_str(r#"{"kind":"pointer_position","x":1,"y":2}"#).unwrap();
        assert_eq!(msg, Message::PointerPosition { x: 1.0, y: 2.0, output: String::new() }, "the output may be missing");
    }
}
