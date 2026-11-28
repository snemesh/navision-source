// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows wholly covered by what is opaque over them hear no frame
//! callbacks: what they draw is not seen. A frame's render tells which
//! elements it skipped as not visible (Smithay's damage tracker,
//! [`RenderElementPresentationState::Skipped`]); a window none of whose
//! surfaces was drawn is covered on that output until a frame draws one.
//! Mutter and KWin answer only the surfaces they painted. Live, 2026-10-29:
//! Claude Desktop under a fullscreen terminal still drew 65 frames a
//! second, 59 ms of GPU each second, for nothing.
//!
//! Only other apps' windows cover one: under the shell's glass (the control
//! centre, the Dock) a window shows blurred, and the render skips it only
//! because the glass is opaque — it is seen, and goes on drawing. A window
//! skipped by the render whose place on the output the windows above it
//! fill is covered (its own shadow past the screen's edge does not count:
//! live, Claude Desktop under a fullscreen terminal was never covered).
//!
//! A window the frame has none of, in its place on the output under
//! windows that fill it, is covered too: the shell builds nothing under a
//! fullscreen window.
//!
//! A frame that drew nothing (an empty render) tells nothing: a covered
//! window stays covered until what covers it moves, and that move is drawn.

use super::layer_cover;
use crate::state::NovaState;
use smithay::{
    backend::renderer::element::{Id, RenderElementPresentationState, RenderElementStates},
    desktop::{layer_map_for_output, Window},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
    wayland::{compositor::with_states, seat::WaylandFocus, shell::wlr_layer::Layer},
};
use std::cell::RefCell;

/// The outputs a window's toplevel was covered on in their last frames.
#[derive(Default)]
struct CoveredOn(RefCell<Vec<Output>>);

/// What a frame's render said of a window's surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// One was drawn (or scanned out).
    Drawn,
    /// All it had in the frame were skipped as not visible.
    Covered,
    /// None was in the frame.
    Absent,
}

impl NovaState {
    /// A frame on `output` was rendered with `states`: every window on it
    /// learns whether it was covered there. For the profile: the windows
    /// covered, and those the render skipped that others do not cover.
    pub fn note_covered(&self, output: &Output, states: &RenderElementStates) -> (u32, u32) {
        let (mut covered, mut unfilled) = (0, 0);
        let space = self.wm.space();
        let windows: Vec<_> = space.elements().collect();
        for (i, window) in windows.iter().enumerate() {
            let Some(root) = window.wl_surface() else { continue };
            let seen = seen(window, states);
            if seen == Seen::Drawn {
                set_covered(&root, output, false);
                continue;
            }
            // What lies off this output (a shadow past the screen's edge) is
            // not covered by anything, and need not be.
            let shown = space.element_bbox(window).zip(space.output_geometry(output)).and_then(|(b, o)| b.intersection(o));
            // The space runs bottom to top: those after it are above it.
            let above = windows[i + 1..].iter().filter_map(|w| space.element_bbox(w));
            let filled = shown.is_some_and(|b| filled(b, above));
            match verdict(seen, filled) {
                Some(true) => {
                    covered += 1;
                    set_covered(&root, output, true);
                }
                Some(false) => {
                    unfilled += 1;
                    set_covered(&root, output, false);
                }
                None => {}
            }
        }
        self.note_layers_covered(output);
        (covered, unfilled)
    }
}

impl NovaState {
    /// After a frame on `output`: each bottom or background layer surface
    /// there learns whether the windows over it cover it (`super::layer_cover`).
    fn note_layers_covered(&self, output: &Output) {
        let space = self.wm.space();
        let Some(out) = space.output_geometry(output) else { return };
        // The frames of the desktop shown, title bars and all; none while desktops slide.
        let windows: Vec<Rectangle<i32, Logical>> = match self.wm.head_of(output) {
            Some(head) if self.desk_shown(head.id).is_none() => {
                self.wm.desktop().output_placements(head.id).into_iter().map(|p| layer_cover::within(self.wm.shown(p).frame)).collect()
            }
            _ => Vec::new(),
        };
        let map = layer_map_for_output(output);
        for layer in map.layers().filter(|l| matches!(l.layer(), Layer::Bottom | Layer::Background)) {
            let Some(geo) = map.layer_geometry(layer) else { continue };
            let at = (out.loc.x + geo.loc.x, out.loc.y + geo.loc.y);
            set_covered(layer.wl_surface(), output, layer_cover::layer_covered(layer.wl_surface(), at, &windows));
        }
    }
}

/// Whether the toplevel `root` was covered on `output` in its last frame
/// there that drew any of it.
pub fn covered_on(root: &WlSurface, output: &Output) -> bool {
    with_states(root, |s| s.data_map.get::<CoveredOn>().is_some_and(|c| c.0.borrow().contains(output)))
}

fn set_covered(root: &WlSurface, output: &Output, covered: bool) {
    with_states(root, |s| {
        let mut on = s.data_map.get_or_insert(CoveredOn::default).0.borrow_mut();
        let was = on.iter().position(|o| o == output);
        match (covered, was) {
            (true, None) => on.push(output.clone()),
            (false, Some(i)) => {
                on.swap_remove(i);
            }
            _ => {}
        }
    });
}

/// Whether `rects` fill all of `place`.
pub(crate) fn filled(place: Rectangle<i32, Logical>, rects: impl IntoIterator<Item = Rectangle<i32, Logical>>) -> bool {
    place.subtract_rects(rects).is_empty()
}

fn seen(window: &Window, states: &RenderElementStates) -> Seen {
    let mut seen = Seen::Absent;
    window.with_surfaces(|surface, _| {
        if seen == Seen::Drawn {
            return;
        }
        if let Some(state) = states.element_render_state(Id::from_wayland_resource(surface)) {
            seen = judge(seen, state.presentation_state);
        }
    });
    seen
}

/// Whether a window not drawn in a frame is now covered on its output,
/// from what the render said of it and whether the windows above fill its
/// place there; `None`: it keeps what it was.
fn verdict(seen: Seen, filled: bool) -> Option<bool> {
    match seen {
        Seen::Drawn => Some(false),
        Seen::Covered => Some(filled),
        // Under a fullscreen window the shell builds none of it, and the
        // render never hears of it (live 2026-10-30: Claude Desktop under a
        // fullscreen terminal, 81 ms of GPU a second). Elsewhere — another
        // output, a desktop not shown — it keeps what it was.
        Seen::Absent => filled.then_some(true),
    }
}

/// A window's verdict so far, and one more of its surfaces' states.
fn judge(so_far: Seen, state: RenderElementPresentationState) -> Seen {
    match (so_far, state) {
        (Seen::Drawn, _) => Seen::Drawn,
        (_, RenderElementPresentationState::Skipped) => Seen::Covered,
        _ => Seen::Drawn,
    }
}

#[cfg(test)]
mod tests {
    use super::{filled, judge, verdict, Seen};
    use smithay::utils::Rectangle;
    use smithay::backend::renderer::element::RenderElementPresentationState as P;

    #[test]
    fn a_window_is_covered_only_when_all_its_surfaces_in_the_frame_were_skipped() {
        let drawn = P::Rendering { reason: None };
        assert_eq!(judge(Seen::Absent, P::Skipped), Seen::Covered);
        assert_eq!(judge(Seen::Covered, P::Skipped), Seen::Covered);
        assert_eq!(judge(Seen::Covered, drawn), Seen::Drawn, "a popup or subsurface drawn: seen");
        assert_eq!(judge(Seen::Drawn, P::Skipped), Seen::Drawn, "a covered subsurface of a drawn window");
        assert_eq!(judge(Seen::Absent, P::ZeroCopy), Seen::Drawn, "scanned out straight");
    }

    #[test]
    fn a_window_the_frame_has_none_of_is_covered_only_under_windows_that_fill_its_place() {
        assert_eq!(verdict(Seen::Absent, true), Some(true), "under a fullscreen window the shell builds none of it");
        assert_eq!(verdict(Seen::Absent, false), None, "another output or desktop: it keeps what it was");
        assert_eq!(verdict(Seen::Covered, false), Some(false), "under the shell's glass: seen");
        assert_eq!(verdict(Seen::Covered, true), Some(true));
        assert_eq!(verdict(Seen::Drawn, true), Some(false));
    }

    #[test]
    fn only_windows_above_that_fill_its_place_cover_a_window() {
        let place = Rectangle::new((100, 100).into(), (800, 600).into());
        let screen = Rectangle::new((0, 0).into(), (1920, 1080).into());
        assert!(filled(place, [screen]), "a fullscreen window over it");
        assert!(!filled(place, []), "nothing over it: what hid it was the shell's glass");
        let left = Rectangle::new((0, 0).into(), (500, 1080).into());
        let right = Rectangle::new((500, 0).into(), (1420, 1080).into());
        assert!(filled(place, [left, right]), "two halves");
        assert!(!filled(place, [left]), "half of it");
    }
}
