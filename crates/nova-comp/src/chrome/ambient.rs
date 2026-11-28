// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's ambient animation — star dust that twinkles, waves that
//! drift — and when it may wake the loop: only while some output shows what
//! a tick changes. Locked, on another VT, under another program's wallpaper
//! or a fullscreen window, none of it can be seen, so nothing ticks and the
//! loop sleeps. Nor while the user is away: after [`REST`] without input
//! the wallpaper holds still until the next input. A tick redraws only the
//! wallpaper of the outputs that show it
//! ([`crate::frame::clock::FrameClock::wallpaper_changed`]), not their whole
//! scene, and of that only the stars that changed.

use crate::state::NovaState;
use nova_core::{OutputId, Placement};
use std::time::Instant;

pub use nova_shell_live::ambient::{Ambient, DRIFT_STEP, QUIET, REST, TICK};

/// How much of NovaOS's wallpaper an output shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// None of it: another program's wallpaper or a fullscreen window
    /// covers the output.
    Hidden,
    /// A maximized window or a tiled desktop leaves the strips around the
    /// bars, the dock and between tiles, and what shows through glass: the
    /// stars there twinkle, but the waves do not drift for so little.
    Strips,
    /// The desktop between floating windows.
    Open,
}

impl View {
    /// What the windows of the desktop an output shows leave of its
    /// wallpaper; `covered`: another program's wallpaper covers it.
    pub fn of(placements: &[Placement], tiled: bool, covered: bool) -> Self {
        if covered || placements.iter().any(|p| p.fullscreen) {
            Self::Hidden
        } else if placements.iter().any(|p| p.maximized) || (tiled && !placements.is_empty()) {
            Self::Strips
        } else {
            Self::Open
        }
    }
}

/// What the plan depends on besides the outputs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Conditions {
    /// Settings: star dust, drifting waves.
    pub dust: bool,
    pub motion: bool,
    /// The session is locked: only the locker's surfaces are drawn.
    pub locked: bool,
    /// Another VT has the monitors.
    pub away: bool,
    /// The voice HUD shows: the wallpaper holds still for it.
    pub voice: bool,
    /// No input for [`REST`]: the user is away.
    pub resting: bool,
    /// The GPU cannot keep up: nothing moves on its own
    /// ([`crate::frame::quality`], `Still`).
    pub still: bool,
}

/// What a tick could change on screen now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plan {
    /// Star dust is on and some output shows stars.
    pub twinkle: bool,
    /// Drifting waves are on and some output shows the open desktop.
    pub drift: bool,
}

impl Plan {
    pub fn new(c: Conditions, views: impl IntoIterator<Item = View>) -> Self {
        if c.locked || c.away || c.voice || c.resting || c.still {
            return Self::default();
        }
        let (mut stars, mut open) = (false, false);
        for view in views {
            stars |= view != View::Hidden;
            open |= view == View::Open;
        }
        Self { twinkle: c.dust && stars, drift: c.motion && open }
    }

    /// Whether a tick changes an output that shows `view`; `drifted`: the
    /// waves moved on this tick.
    pub fn changes(&self, view: View, drifted: bool) -> bool {
        (self.twinkle && view != View::Hidden) || (drifted && view == View::Open)
    }

    /// When the tick after one at `last` is due, or `None` when nothing
    /// can change. The stars keep the tick; the waves alone wait until
    /// input is quiet (`quiet_at`, `None` while a grab holds the pointer:
    /// its end is an input event, which plans again).
    pub fn next_tick(&self, last: Instant, quiet_at: Option<Instant>) -> Option<Instant> {
        let tick = last + TICK;
        if self.twinkle {
            Some(tick)
        } else if self.drift {
            quiet_at.map(|quiet| quiet.max(tick))
        } else {
            None
        }
    }
}

impl NovaState {
    /// How much of the wallpaper each output shows.
    pub(crate) fn wallpaper_views(&self) -> Vec<(OutputId, View)> {
        self.wm
            .desktop()
            .outputs()
            .iter()
            .map(|o| (o.id, View::of(&self.wm.desktop().output_placements(o.id), o.tiled_on(o.active_workspace()), self.wallpaper_covered_on(o.id))))
            .collect()
    }

    fn ambient_plan(&self, views: &[(OutputId, View)], now: Instant) -> Plan {
        // A drift step under way is baked to the end first.
        let resting = now >= self.input.last_input() + REST && self.shell.ambient().settled();
        Plan::new(self.ambient_conditions(resting), views.iter().map(|(_, view)| *view))
    }

    /// What may move on `output`'s wallpaper while its user is not away:
    /// a Remote Navision client that runs the clock itself rests it on its
    /// own user's input ([`crate::backend::Backend::client_runs_wall`]).
    pub(crate) fn ambient_awake(&self, output: OutputId) -> Plan {
        let views = self.wallpaper_views();
        Plan::new(self.ambient_conditions(false), views.iter().filter(|(id, _)| *id == output).map(|(_, view)| *view))
    }

    fn ambient_conditions(&self, resting: bool) -> Conditions {
        Conditions {
            dust: self.settings.dust(),
            // A still wallpaper (the hills) has no drift to step.
            motion: self.settings.motion() && self.shell.theme().chosen_wallpaper().style.drifts(),
            locked: self.lock.hides_desktop(),
            away: !self.session.active(),
            voice: self.voice.hud().phase() != nova_render::OrbPhase::Hidden,
            resting,
            still: !self.frame.quality().level().moves(),
        }
    }

    /// When input will have been quiet long enough for the waves to drift;
    /// `None` while a grab holds the pointer.
    fn quiet_at(&self) -> Option<Instant> {
        let since = self.shell.ambient().busy_at().map_or(self.input.last_input(), |b| b.max(self.input.last_input()));
        (!self.pointer_grabbed()).then(|| since + QUIET)
    }

    /// The ambient tick, when one is due and changes what someone sees:
    /// the stars twinkle, the waves step while input is quiet, and each
    /// output that shows the change redraws its wallpaper.
    pub fn ambient_tick(&mut self, now: Instant) {
        if !self.shell.ambient().due(now) || self.client_runs_wall() {
            return;
        }
        let views = self.wallpaper_views();
        let plan = self.ambient_plan(&views, now);
        let drift = plan.drift && self.quiet_at().is_some_and(|at| at <= now);
        if !plan.twinkle && !drift {
            return;
        }
        self.shell.ambient_mut().tick(now, drift);
        if let Some(stats) = self.frame.profile_mut() {
            stats.tick();
        }
        for (id, view) in views {
            if plan.changes(view, drift) {
                self.frame.wallpaper_changed(id);
            }
        }
    }

    /// When the next ambient tick is due; `None` while nothing it would
    /// change can be seen, or the user is away.
    pub fn ambient_next(&self, now: Instant) -> Option<Instant> {
        if (!self.settings.dust() && !self.settings.motion()) || self.client_runs_wall() {
            return None;
        }
        let views = self.wallpaper_views();
        self.ambient_plan(&views, now).next_tick(self.shell.ambient().last(), self.quiet_at())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{Rect, WindowId};
    use std::time::Duration;

    fn win(maximized: bool, fullscreen: bool) -> Placement {
        Placement { id: WindowId(1), frame: Rect::new(0.0, 0.0, 800.0, 600.0), focused: true, maximized, fullscreen, framed: !fullscreen, parent: None }
    }

    const ON: Conditions = Conditions { dust: true, motion: true, locked: false, away: false, voice: false, resting: false, still: false };

    #[test]
    fn windows_and_other_wallpapers_hide_it() {
        assert_eq!(View::of(&[], false, false), View::Open);
        assert_eq!(View::of(&[], true, false), View::Open, "an empty tiled desktop shows the wallpaper");
        assert_eq!(View::of(&[win(false, false)], false, false), View::Open);
        assert_eq!(View::of(&[win(false, false), win(true, false)], false, false), View::Strips);
        assert_eq!(View::of(&[win(false, false)], true, false), View::Strips, "tiles leave the gaps");
        assert_eq!(View::of(&[win(false, false), win(false, true)], false, false), View::Hidden);
        assert_eq!(View::of(&[], false, true), View::Hidden, "another program's wallpaper");
    }

    #[test]
    fn nothing_ticks_that_nobody_sees() {
        let open = [View::Open];
        assert_eq!(Plan::new(ON, open), Plan { twinkle: true, drift: true });
        for hidden in [Conditions { locked: true, ..ON }, Conditions { away: true, ..ON }, Conditions { voice: true, ..ON }, Conditions { resting: true, ..ON }, Conditions { still: true, ..ON }] {
            assert_eq!(Plan::new(hidden, open), Plan::default(), "{hidden:?}");
        }
        assert_eq!(Plan::new(ON, [View::Hidden, View::Hidden]), Plan::default(), "every output covered");
        assert_eq!(Plan::new(ON, []), Plan::default(), "no monitor");
        assert_eq!(Plan::new(Conditions { dust: false, motion: false, ..ON }, open), Plan::default(), "both off");
    }

    #[test]
    fn stars_twinkle_in_the_strips_but_the_waves_wait_for_open_desktop() {
        assert_eq!(Plan::new(ON, [View::Strips]), Plan { twinkle: true, drift: false });
        assert_eq!(Plan::new(Conditions { dust: false, ..ON }, [View::Strips]), Plan::default());
        assert_eq!(Plan::new(ON, [View::Hidden, View::Strips, View::Open]), Plan { twinkle: true, drift: true }, "any output will do");
        let waves = Plan::new(Conditions { dust: false, ..ON }, [View::Strips, View::Open]);
        assert_eq!(waves, Plan { twinkle: false, drift: true });
    }

    #[test]
    fn a_tick_redraws_only_the_outputs_that_show_it() {
        let both = Plan { twinkle: true, drift: true };
        assert!(both.changes(View::Strips, true) && both.changes(View::Open, false));
        assert!(!both.changes(View::Hidden, true));
        let waves = Plan { twinkle: false, drift: true };
        assert!(waves.changes(View::Open, true));
        assert!(!waves.changes(View::Open, false), "input was not quiet: the waves held still");
        assert!(!waves.changes(View::Strips, true));
    }

    #[test]
    fn the_tick_wakes_only_while_something_can_change() {
        let t0 = Instant::now();
        let quiet = t0 + Duration::from_secs(1);
        assert_eq!(Plan { twinkle: true, drift: true }.next_tick(t0, Some(quiet)), Some(t0 + TICK));
        assert_eq!(Plan { twinkle: true, drift: false }.next_tick(t0, None), Some(t0 + TICK), "the stars do not wait for input");
        let waves = Plan { twinkle: false, drift: true };
        assert_eq!(waves.next_tick(t0, Some(quiet)), Some(quiet), "the waves wait for quiet input");
        assert_eq!(waves.next_tick(t0, Some(t0)), Some(t0 + TICK), "and then keep the tick");
        assert_eq!(waves.next_tick(t0, None), None, "a grab holds them until it ends");
        assert_eq!(Plan::default().next_tick(t0, Some(t0)), None);
    }
}
