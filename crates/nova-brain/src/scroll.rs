// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How far the transcript and the sidebar are scrolled, as the window sets
//! them each frame, and whether the transcript follows new content.

/// The scroll of the window's two lists.
pub struct Scroll {
    /// The transcript's scroll from its top.
    pub transcript: f32,
    /// Whether the transcript follows new content at its bottom.
    pub stick: bool,
    /// The sidebar's scroll from its top.
    pub sidebar: f32,
    /// How far past an edge the transcript and the sidebar are drawn (a
    /// touchpad's pull, set by the window each frame): drawn at their
    /// scroll plus this.
    pub over: f32,
    pub sidebar_over: f32,
}

impl Default for Scroll {
    /// At the top, following new content.
    fn default() -> Self {
        Scroll { transcript: 0.0, stick: true, sidebar: 0.0, over: 0.0, sidebar_over: 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_follows_the_transcript_from_the_top() {
        let s = Scroll::default();
        assert!(s.stick);
        assert_eq!((s.transcript, s.sidebar, s.over, s.sidebar_over), (0.0, 0.0, 0.0, 0.0));
    }
}
