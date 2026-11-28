// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Geometry of window frames.
//!
//! The domain works with whole frames; clients only know their content area.
//! With our frame ([`nova_core::Window::framed`]) the content sits under our
//! title bar, unless the client took the title strip (nova-frame-v1,
//! `handlers/frame.rs`); a client that decorates itself, or a fullscreen
//! one, gets the whole frame too.

use nova_core::Rect;

/// Height of the title bar drawn by the compositor (logical px).
pub const TITLEBAR_H: f32 = 44.0;

/// What NovaOS draws around a window's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decor {
    /// Nothing: the client draws its own frame, or the window is fullscreen.
    None,
    /// NovaOS's frame, its title bar over the content.
    Titled,
    /// NovaOS's frame, the content running under its title strip, which
    /// the client draws as its toolbar.
    Strip,
}

impl Decor {
    /// For a window with our frame or without, that took the title strip or not.
    pub fn of(framed: bool, strip: bool) -> Self {
        match (framed, strip) {
            (false, _) => Decor::None,
            (true, false) => Decor::Titled,
            (true, true) => Decor::Strip,
        }
    }

    /// How far below the frame's top the content starts.
    fn top(self) -> f32 {
        if self == Decor::Titled { TITLEBAR_H } else { 0.0 }
    }
}

/// Client content size for a frame size.
pub fn client_size(frame: (f32, f32), decor: Decor) -> (i32, i32) {
    (frame.0.round().max(1.0) as i32, (frame.1 - decor.top()).round().max(1.0) as i32)
}

/// Frame size for a client content size.
pub fn frame_size(client: (i32, i32), decor: Decor) -> (f32, f32) {
    (client.0 as f32, client.1 as f32 + decor.top())
}

/// Top-left corner of the client content for a frame.
pub fn content_origin(frame: Rect, decor: Decor) -> (f32, f32) {
    (frame.x, frame.y + decor.top())
}

/// The frame around client content of `client` size at `origin`.
pub fn frame_around(origin: (f32, f32), client: (i32, i32), decor: Decor) -> Rect {
    let (w, h) = frame_size(client, decor);
    Rect::new(origin.0, origin.1 - decor.top(), w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_and_client_sizes_round_trip() {
        let d = Decor::Titled;
        assert_eq!(client_size(frame_size((800, 556), d), d), (800, 556));
        assert_eq!(content_origin(Rect::new(10.0, 50.0, 800.0, 600.0), d), (10.0, 94.0));
        let frame = frame_around((10.0, 94.0), (800, 556), d);
        assert_eq!(frame, Rect::new(10.0, 50.0, 800.0, 600.0));
        assert_eq!(content_origin(frame, d), (10.0, 94.0));
    }

    #[test]
    fn client_side_decorations_take_the_whole_frame() {
        let d = Decor::of(false, true);
        assert_eq!(d, Decor::None);
        assert_eq!(frame_size((800, 556), d), (800.0, 556.0));
        assert_eq!(client_size((800.0, 600.0), d), (800, 600));
        assert_eq!(content_origin(Rect::new(10.0, 50.0, 800.0, 600.0), d), (10.0, 50.0));
    }

    #[test]
    fn a_client_with_the_title_strip_gets_the_whole_frame_in_ours() {
        let d = Decor::of(true, true);
        assert_eq!(d, Decor::Strip);
        assert_eq!(client_size((800.0, 600.0), d), (800, 600));
        assert_eq!(content_origin(Rect::new(10.0, 50.0, 800.0, 600.0), d), (10.0, 50.0));
        assert_eq!(Decor::of(true, false), Decor::Titled);
    }
}
