// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's own limits at its opening: a dialog of one size (polkit's
//! password window) — smallest and largest the same — opens at that size,
//! and a window with a smallest size bigger than the one NovaOS picks for
//! new windows (Settings) opens at least that big; centred where an
//! ordinary window would have opened. Settings and «Программы» stand
//! where their panels stood, and keep inside the room for windows when the
//! monitor's mode or scale changes ([`NovaState::own_frames_follow`]).

use crate::state::NovaState;
use nova_core::{Command, Rect, WindowId};
use smithay::wayland::{
    compositor::with_states,
    shell::xdg::{SurfaceCachedState, ToplevelSurface},
};

/// The smallest and largest sizes `toplevel`'s client set (0: none).
fn limits(toplevel: &ToplevelSurface) -> ((i32, i32), (i32, i32)) {
    with_states(toplevel.wl_surface(), |s| {
        let mut cached = s.cached_state.get::<SurfaceCachedState>();
        let current = cached.current();
        ((current.min_size.w, current.min_size.h), (current.max_size.w, current.max_size.h))
    })
}

/// The smallest size `toplevel`'s client can be drawn in (0: none set).
pub fn min_size(toplevel: &ToplevelSurface) -> (i32, i32) {
    limits(toplevel).0
}

/// The size `toplevel` must have, when its client fixed one (min = max,
/// both sides set).
pub fn fixed_size(toplevel: &ToplevelSurface) -> Option<(i32, i32)> {
    let (min, max) = limits(toplevel);
    fixed(min, max)
}

/// The frame a window opening in `frame` needs to hold a body of at least
/// `least` (its frame for that body); none when it holds it already.
fn grown(frame: Rect, least: (f32, f32)) -> Option<(f32, f32)> {
    (least.0 > frame.w || least.1 > frame.h).then_some((frame.w.max(least.0), frame.h.max(least.1)))
}

fn fixed(min: (i32, i32), max: (i32, i32)) -> Option<(i32, i32)> {
    (min == max && min.0 > 0 && min.1 > 0).then_some(min)
}

/// `frame` of the size a fixed window needs, centred on `around` (where
/// the window was going to open).
fn centred(around: Rect, frame: (f32, f32)) -> Rect {
    Rect::new((around.x + (around.w - frame.0) / 2.0).round(), (around.y + (around.h - frame.1) / 2.0).round(), frame.0, frame.1)
}

/// The height Settings open at where the screen has room: their tallest
/// section (Клавиатура) without scrolling, as the panel was.
const SETTINGS_H: f32 = 710.0;

/// Settings' window on a screen `screen` (logical) whose room for windows
/// is `area` (between the top bar and the dock): the panel's place, no
/// smaller than the app's smallest frame `least` nor larger than the room —
/// a page taller than the window scrolls.
fn settings_frame(screen: Rect, area: Rect, least: (f32, f32)) -> Rect {
    let (ow, oh) = (screen.w, screen.h);
    let w = (ow * 0.52).round().max(least.0).min(area.w).max(1.0);
    let h = (oh * 0.64).round().max(least.1).max(SETTINGS_H).min(area.h).max(1.0);
    let x = (screen.x + ((ow - w) / 2.0).round()).clamp(area.x, (area.x + area.w - w).max(area.x));
    let y = (screen.y + 96.0).clamp(area.y, (area.y + area.h - h).max(area.y));
    Rect::new(x, y, w, h)
}

/// A frame moved and shrunk to lie in `area`, as it is when it does.
fn within(frame: Rect, area: Rect) -> Rect {
    let (w, h) = (frame.w.min(area.w), frame.h.min(area.h));
    let x = frame.x.clamp(area.x, (area.x + area.w - w).max(area.x));
    let y = frame.y.clamp(area.y, (area.y + area.h - h).max(area.y));
    Rect::new(x, y, w, h)
}

impl NovaState {
    /// Before the first configure of window `id`: a fixed-size toplevel
    /// gets its own size, centred.
    pub fn open_fixed_size(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        let Some(window) = self.wm.desktop().window(id) else { return };
        if window.app_id == "nova-programs" {
            return self.programs_frame();
        }
        let decor = self.wm.decor(id, window.framed());
        if window.app_id == "nova-settings" {
            let min = with_states(toplevel.wl_surface(), |s| s.cached_state.get::<SurfaceCachedState>().current().min_size);
            let least = crate::windows::decor::frame_size((min.w.max(1), min.h.max(1)), decor);
            let area = self.wm.desktop().output(window.output).map_or(self.wm.screen(window.output), |o| o.config().work_area);
            let frame = settings_frame(self.wm.screen(window.output), area, least);
            let fx = self.wm.desktop_mut().apply(Command::RequestFrame { id, frame });
            return self.run_effects(fx);
        }
        let frame = match fixed_size(toplevel) {
            Some(size) => {
                tracing::debug!(?size, "a fixed-size window opens at its size");
                centred(window.floating, crate::windows::decor::frame_size(size, decor))
            }
            None => {
                let (min, _) = limits(toplevel);
                if min.0 <= 0 && min.1 <= 0 {
                    return;
                }
                let least = crate::windows::decor::frame_size((min.0.max(1), min.1.max(1)), decor);
                let Some(size) = grown(window.floating, least) else { return };
                tracing::debug!(?min, "a window opens at least as big as it asks");
                centred(window.floating, size)
            }
        };
        let fx = self.wm.desktop_mut().apply(Command::RequestFrame { id, frame });
        self.run_effects(fx);
    }
}

impl NovaState {
    /// A monitor changed its mode, scale or place, or one went away: the
    /// «Программы» window takes the size of its rows there again, and
    /// Settings, where the user may have put them, are only moved and
    /// shrunk into the room for windows if they left it — under the dock
    /// or off the screen.
    pub(crate) fn own_frames_follow(&mut self) {
        self.programs_frame();
        let settings: Vec<WindowId> = self.wm.desktop().all_windows().filter(|id| self.wm.app_id(*id) == "nova-settings").collect();
        for id in settings {
            let Some(w) = self.wm.desktop().window(id) else { continue };
            let Some(area) = self.wm.desktop().output(w.output).map(|o| o.config().work_area) else { continue };
            let frame = within(w.floating, area);
            if frame != w.floating {
                let fx = self.wm.desktop_mut().apply(Command::RequestFrame { id, frame });
                self.run_effects(fx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_equal_limits_on_both_sides_fix_a_size() {
        assert_eq!(fixed((460, 300), (460, 300)), Some((460, 300)));
        assert_eq!(fixed((460, 300), (0, 0)), None, "no largest size");
        assert_eq!(fixed((0, 0), (0, 0)), None);
        assert_eq!(fixed((460, 300), (460, 900)), None);
    }

    #[test]
    fn a_window_grows_only_to_its_smallest_size() {
        let at = Rect::new(0.0, 0.0, 1138.0, 607.0);
        assert_eq!(grown(at, (760.0, 710.0)), Some((1138.0, 710.0)), "taller, as wide as it was");
        assert_eq!(grown(at, (320.0, 200.0)), None, "small enough already");
    }

    #[test]
    fn settings_open_where_the_panel_stood_and_inside_the_room_for_windows() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let area = Rect::new(12.0, 50.0, 1896.0, 934.0);
        assert_eq!(settings_frame(screen, area, (760.0, 420.0)), Rect::new(461.0, 96.0, 998.0, 710.0), "as the panel at 1920 × 1080");
        // 1280 × 720 (a 4K monitor at scale 3): the dock leaves 560 px.
        let small = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let room = Rect::new(12.0, 50.0, 1256.0, 560.0);
        let f = settings_frame(small, room, (760.0, 420.0));
        assert!(f.y >= room.y && f.y + f.h <= room.y + room.h, "not under the dock: {f:?}");
        assert_eq!(f.h, 560.0, "the page scrolls instead");
        // On a second monitor, from its own corner.
        let right = settings_frame(Rect::new(1920.0, 0.0, 1920.0, 1080.0), Rect::new(1932.0, 50.0, 1896.0, 934.0), (760.0, 420.0));
        assert_eq!((right.x, right.y), (2381.0, 96.0));
    }

    #[test]
    fn a_frame_that_left_the_room_is_moved_and_shrunk_into_it() {
        let room = Rect::new(12.0, 50.0, 1256.0, 560.0);
        assert_eq!(within(Rect::new(300.0, 96.0, 998.0, 710.0), room), Rect::new(270.0, 50.0, 998.0, 560.0));
        let inside = Rect::new(100.0, 100.0, 600.0, 400.0);
        assert_eq!(within(inside, room), inside, "one inside stays as it is");
    }

    #[test]
    fn the_dialog_opens_in_the_middle_of_where_the_window_would_have() {
        let r = centred(Rect::new(100.0, 50.0, 1000.0, 600.0), (460.0, 300.0));
        assert_eq!((r.x, r.y, r.w, r.h), (370.0, 200.0, 460.0, 300.0));
    }
}
