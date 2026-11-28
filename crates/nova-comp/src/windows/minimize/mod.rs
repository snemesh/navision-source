// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Minimizing on the compositor's side. The domain hides a window
//! (`Command::Minimize`) and shows it again when it is focused; here the
//! window flies into its dock icon and back out of it ([`flight`], the
//! shared flight, drawn by [`snap`]), and a click on the dock minimizes or
//! brings back an app's window ([`dock`]).

mod dock;
mod flight;
mod snap;

pub use flight::Flights;
pub use snap::{flight_elements, Snaps};

use crate::frame::clock::Motion;
use crate::state::NovaState;
use flight::Way;
use nova_core::{Placement, WindowId};
use nova_shell_live::windows::Start;
use std::time::Instant;

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// a client that asks for `minimize` flies the window into the dock and
/// back itself, with the shared flight, as told by [`Start::Minimized`]
/// and [`Start::Restored`].
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "minimize" };

impl NovaState {
    /// The domain minimized `id` from where `from` drew it: it flies into
    /// its dock icon.
    /// With less motion it dissolves where it was.
    pub(crate) fn window_minimized(&mut self, id: WindowId, from: Placement) {
        let Some(picture) = crate::render::framed_at(self, id, &from, true) else { return };
        let icon = self.dock_icon(id);
        self.window_motion.note(Start::Minimized { id, icon });
        self.shell.flights_mut().launch(id, Way::ToDock, picture, icon, Instant::now(), self.settings.motion());
        self.frame.animate(Motion::Minimize, true);
    }

    /// A minimized `id` is shown again: it flies out of its dock icon to
    /// where it is placed, and shows there once it lands; with less motion
    /// it dissolves in there. One on its way into the dock turns back.
    pub(crate) fn window_restored(&mut self, id: WindowId) {
        let Some(picture) = crate::render::framed(self, id, true) else { return };
        let icon = self.dock_icon(id);
        self.window_motion.note(Start::Restored { id, icon });
        self.shell.flights_mut().launch(id, Way::FromDock, picture, icon, Instant::now(), self.settings.motion());
        self.frame.animate(Motion::Minimize, true);
    }

    /// After dispatch: flights that arrived end; a frame per vblank while
    /// any is on its way.
    pub fn minimize_tick(&mut self, now: Instant) {
        let moving = self.shell.flights_mut().tick(now);
        self.frame.animate(Motion::Minimize, moving);
    }
}

#[cfg(test)]
mod tests {
    //! The flight's poses as the compositor draws them before they move
    //! into `nova-shell-live` (T22), at its start, half way and on its last
    //! frame before it lands: the move must not change one. The client's
    //! copy of these numbers (`nova-shell-live/src/windows/minimize.rs`)
    //! is how it flies the same, frame for frame.

    use super::*;
    use crate::render::Framed;
    use nova_anim::RectF;
    use nova_shell_ui::WinInfo;
    use std::time::Duration;

    const WINDOW: RectF = RectF { x: 400.0, y: 200.0, w: 800.0, h: 600.0 };
    const ICON: RectF = RectF { x: 900.0, y: 1010.0, w: 56.0, h: 56.0 };

    fn picture() -> Framed {
        let frame = RectF::new(20.0, 20.0, 760.0, 560.0);
        let info = WinInfo {
            id: WindowId(1),
            frame,
            title: String::new(),
            app_id: String::new(),
            focused: true,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: frame,
            dialog: false,
            alpha: 1.0,
            shade: 0.0,
            scale: 1.0,
            lit: 1.0,
            picture: false,
            spark: None,
            tabs: Vec::new(),
            tab_drop: None,
        };
        Framed { info, size: (WINDOW.w, WINDOW.h), origin: (WINDOW.x as f64, WINDOW.y as f64) }
    }

    /// A pose on frame `ms`: x, y, w, h, alpha.
    type At = (u64, [f32; 5]);

    /// Window 1 set off as `legs` say (at that many ms, that way), a
    /// frame every 16 ms: its pose on each frame while it flies.
    fn fly(legs: &[(u64, Way)], motion: bool) -> Vec<At> {
        let t0 = Instant::now();
        let mut f = Flights::default();
        let mut out = Vec::new();
        let mut n = 0;
        loop {
            let now = t0 + Duration::from_millis(n);
            for (_, way) in legs.iter().filter(|(at, _)| *at == n) {
                f.launch(WindowId(1), *way, picture(), ICON, now, motion);
            }
            if n > 0 && !f.tick(now) {
                return out;
            }
            let p = f.pose(f.iter().next().expect("one flight"));
            out.push((n, [p.rect.x, p.rect.y, p.rect.w, p.rect.h, p.alpha]));
            n += 16;
            assert!(n < 3000, "it never lands");
        }
    }

    /// `got` flew `frames` frames and was drawn as `want` on each of its frames.
    fn unchanged(name: &str, got: &[At], frames: usize, want: &[At]) {
        assert_eq!(got.len(), frames, "{name}: it lands on another frame");
        for (ms, was) in want {
            let (_, p) = got.iter().find(|(n, _)| n == ms).unwrap_or_else(|| panic!("{name}: no frame at {ms} ms"));
            assert!(p.iter().zip(was).all(|(a, b)| (a - b).abs() < 1e-3), "{name} at {ms} ms: {p:?}, was {was:?}");
        }
    }

    /// T29 (3): the flight into the Dock and back is the client's, with
    /// the shared code, when it asks for `minimize`.
    #[test]
    fn a_client_that_asks_for_minimize_flies_it_itself() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "minimize" });
    }

    /// The body of `fn name` in this file, as written.
    fn body(name: &str) -> &'static str {
        let file = include_str!("mod.rs");
        let start = file.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name} in minimize/mod.rs"));
        let end = start + file[start..].find("\n    }\n").unwrap_or_else(|| panic!("the end of fn {name}"));
        &file[start..end]
    }

    /// T29 (1): a window that flies into its Dock icon, or out of it, is
    /// told to the client as a start (`Start::Minimized`/`Restored`, the
    /// icon it flies to with it), as a tab's drop is: a client that flies
    /// it starts the same flight. (By the source: no test builds the
    /// compositor's whole state.)
    #[test]
    fn the_flights_are_told_as_starts() {
        for (name, start) in [("window_minimized", "Start::Minimized"), ("window_restored", "Start::Restored")] {
            let body = body(name);
            assert!(body.contains(".note(") && body.contains(start), "fn {name} tells no {start} to the client:\n{body}");
        }
    }

    /// Taken from the compositor's own flight before T22: at its start,
    /// at 160 ms, half way and on its last frame.
    #[test]
    fn flight_poses_unchanged() {
        let to = fly(&[(0, Way::ToDock)], true);
        unchanged("into the dock", &to, 40, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (160, [787.26514, 832.7913, 223.74939, 167.81207, 0.5949949]),
            (320, [886.29065, 994.599, 76.399475, 57.29956, 0.013451695]),
            (624, [899.78735, 1016.6525, 56.316467, 42.237366, 3.3974648e-6]),
        ]);
        let from = fly(&[(0, Way::FromDock)], true);
        unchanged("out of the dock", &from, 35, &[
            (0, [900.0, 1017.0, 56.0, 42.0, 0.0]),
            (160, [474.88458, 322.3614, 688.5718, 516.42883, 1.0]),
            (272, [412.8239, 220.95427, 780.918, 585.68854, 1.0]),
            (544, [400.15854, 200.25905, 799.7641, 599.82306, 1.0]),
        ]);
        let turned = fly(&[(0, Way::ToDock), (128, Way::FromDock)], true);
        unchanged("turned back at 128 ms", &turned, 42, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (160, [705.67566, 699.47406, 345.15457, 258.86594, 0.9976297]),
            (336, [428.07904, 245.88116, 758.2184, 568.66376, 1.0]),
            (656, [400.16333, 200.26688, 799.75696, 599.81775, 1.0]),
        ]);
        let dissolved = fly(&[(0, Way::ToDock)], false);
        unchanged("with less motion", &dissolved, 8, &[
            (0, [400.0, 200.0, 800.0, 600.0, 1.0]),
            (64, [400.0, 200.0, 800.0, 600.0, 0.16642892]),
            (112, [400.0, 200.0, 800.0, 600.0, 0.0024715066]),
        ]);
    }
}
