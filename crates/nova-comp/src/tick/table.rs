// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's tickers, in the order they run after each wake of the
//! loop and before the frame ([`NovaState::after_dispatch`]); the same
//! table gives the loop its next wake ([`super::next_due`]). A new feature
//! with time-based work adds its line here: its tick and its [`super::Wake`].

use super::{
    Paced, Ticker,
    Wake::{At, Event, Frame},
};
use crate::{frame::clock::Motion, state::NovaState};
use std::time::Instant;

impl Paced for NovaState {
    /// While anything animates, where the backend does not pace its
    /// monitors itself ([`crate::frame::clock::FrameClock::wakes_for_motion`]).
    fn frame_due(&self, now: Instant) -> Option<Instant> {
        self.frame.wakes_for_motion().then(|| self.frame.next_vblank(now))
    }

    fn tick_time(&mut self, now: Instant) -> Instant {
        self.frame.tick_time(now)
    }

    fn scene_marked(&self) -> Option<bool> {
        self.frame.profile().is_some().then(|| self.frame.scene_marked())
    }

    fn marked_by(&mut self, by: &'static str) {
        if let Some(stats) = self.frame.profile_mut() {
            stats.marked(by);
        }
    }
}

/// After-dispatch work, in order. Order matters where one tick reads what
/// an earlier one left: the frame statistics count the wake before
/// anything runs; voice is taken in before the frame clock is asked what
/// moves; the panels' output is settled before the ticks that draw them;
/// the app looks are refreshed after the ticks that change them, and the
/// space and popups are tidied last, just before the frame.
pub static TICKERS: &[Ticker<NovaState>] = &[
    // The frame statistics (`NOVA_FRAME_STATS`) count every wake and report on their own deadline.
    Ticker {
        name: "profile",
        tick: |s, _| {
            if let Some(stats) = s.frame.profile_mut() {
                stats.wakeup();
            }
        },
        wake: At(|s, _| s.frame.profile().and_then(|p| p.deadline())),
    },
    // The orb and dictation tick at the monitor's pace while they run;
    // `nova-voxd` has its own deadlines (an overdue answer, its linger).
    Ticker {
        name: "voice",
        tick: |s, now| {
            s.poll_voice();
            s.voice.release_idle(now);
        },
        wake: At(|s, now| [s.voice.ticking().then(|| s.frame.next_vblank(now)), s.voice.next_due()].into_iter().flatten().min()),
    },
    // A notch of the wheel glides to its client: a piece at each vblank, nothing at rest.
    Ticker { name: "wheel", tick: NovaState::wheel_tick, wake: At(NovaState::wheel_next) },
    // A frame per vblank while dock icons bounce, and one more to land them.
    Ticker {
        name: "launch",
        tick: |s, now| {
            if !s.shell.starting().is_empty() {
                // Windows with content: one that has only been asked for is not there yet.
                let shown = |id| s.wm.window(id).is_some_and(crate::xwayland::drawn);
                let windows: Vec<_> = s.wm.desktop().all_windows().filter(|&id| shown(id)).map(|id| (id, s.wm.app_id(id))).collect();
                let ended = crate::programs::launch::settle_starts(s.shell.starting_mut(), &windows, now);
                s.unwatch(ended);
            }
            let at = s.dock_where();
            s.frame.animate_on(Motion::Launch, at, !s.shell.starting().is_empty());
        },
        wake: Frame,
    },
    // The top bar's clock turns over; the theme may follow the time of day.
    Ticker {
        name: "clock",
        tick: |s, _| {
            let minute = crate::top_bar::clock::minute_stamp();
            if minute != s.shell.clock_minute() {
                s.shell.set_clock_minute(minute);
                // The lock screen's clock, on every monitor; else only the
                // monitors whose top bar shows the clock.
                if s.own_lock_shown() {
                    s.frame.redraw(crate::frame::clock::Redraw::Lock);
                } else if let crate::frame::clock::Where::On(outputs) = s.bar_where() {
                    outputs.into_iter().for_each(|o| s.frame.scene_changed_on(o));
                }
                s.apply_theme();
            }
        },
        wake: At(|_, now| Some(now + crate::top_bar::clock::until_next_minute())),
    },
    // The lock screen's caret blinks, its field shakes, it goes back to rest.
    Ticker { name: "lock", tick: NovaState::lock_tick, wake: At(NovaState::lock_next) },
    // Star dust twinkles and the waves drift where someone can see them.
    Ticker { name: "ambient", tick: NovaState::ambient_tick, wake: At(NovaState::ambient_next) },
    // The panels open where the user works, and stay there.
    Ticker {
        name: "panel output",
        tick: |s, _| {
            let active = s.wm.desktop().active_output();
            if !s.shell.panel_open() || s.shell.panel_output().is_none_or(|o| s.wm.desktop().output(o).is_none()) {
                s.shell.set_panel_output(Some(active));
            }
        },
        wake: Event,
    },
    // What the agent CLIs answered Settings' check with.
    Ticker { name: "assistants", tick: |s, _| s.assistants_tick(), wake: Event },
    // How the model servers answered Settings' look.
    Ticker { name: "servers", tick: |s, _| s.servers_tick(), wake: Event },
    // The models' windows Settings → Контекст read.
    Ticker { name: "windows", tick: |s, _| s.windows_tick(), wake: Event },
    // What «Подписки» found or changed.
    Ticker { name: "subscriptions", tick: |s, _| s.subscriptions_tick(), wake: Event },
    // A CLI's login file changed while a page of sign-ins shows.
    Ticker { name: "logins", tick: |s, _| s.logins_tick(), wake: Event },
    // What tg said of Telegram for Аккаунты.
    Ticker { name: "telegram", tick: |s, _| s.telegram_tick(), wake: Event },
    // A wake due now means the next frame: flashes fade, the thumbnail slides.
    Ticker {
        name: "shot",
        tick: NovaState::shot_tick,
        wake: At(|s, now| s.shot_next(now).map(|at| if at <= now { s.frame.next_vblank(now) } else { at })),
    },
    Ticker { name: "toast", tick: NovaState::toast_tick, wake: At(|s, _| s.toast_next()) },
    // A starting program's window ends its card; the card's seconds turn.
    Ticker { name: "launch card", tick: NovaState::launch_card_tick, wake: At(NovaState::launch_card_next) },
    Ticker { name: "hud", tick: NovaState::hud_tick, wake: At(NovaState::hud_next) },
    Ticker { name: "press", tick: NovaState::press_tick, wake: Frame },
    Ticker { name: "recolor", tick: NovaState::recolor_tick, wake: Frame },
    Ticker { name: "night", tick: NovaState::night_tick, wake: Frame },
    Ticker { name: "dialogs", tick: NovaState::dialogs_tick, wake: Frame },
    // A frame per vblank while a menu grows in or one that closed fades out.
    Ticker { name: "menus", tick: NovaState::menus_tick, wake: Frame },
    Ticker { name: "window motion", tick: NovaState::window_motion_tick, wake: Frame },
    // A new tab shows once its terminal drew; its drop flies at the monitor's pace.
    Ticker { name: "tab drop", tick: NovaState::tab_drop_tick, wake: Frame },
    Ticker { name: "reveal", tick: NovaState::reveal_tick, wake: Frame },
    Ticker { name: "segments", tick: NovaState::segments_tick, wake: Frame },
    Ticker { name: "desk slide", tick: NovaState::desk_slide_tick, wake: Frame },
    Ticker { name: "control", tick: NovaState::control_tick, wake: Frame },
    Ticker { name: "command bar", tick: NovaState::command_tick, wake: Frame },
    Ticker { name: "minimize", tick: NovaState::minimize_tick, wake: Frame },
    Ticker { name: "wallpaper", tick: NovaState::wallpaper_tick, wake: Frame },
    Ticker { name: "dock and bar", tick: NovaState::dock_bar_tick, wake: At(|s, _| s.dock_bar_next()) },
    Ticker { name: "agents", tick: NovaState::agents_tick, wake: At(|s, _| s.agents_next()) },
    // The Помощник's banner: after the agents, whose watcher brings its news.
    Ticker { name: "notices", tick: NovaState::notices_tick, wake: At(|s, _| s.notices_next()) },
    Ticker { name: "spark", tick: NovaState::spark_tick, wake: Frame },
    Ticker { name: "app looks", tick: |s, _| s.refresh_looks(), wake: Event },
    // A monitor that came back shows the desktop it showed before the restart.
    Ticker { name: "layout desktops", tick: |s, _| s.layout_desktops(), wake: Event },
    // The agent's hands: the next step, the halo (at the vblank while it fades), a settle.
    Ticker { name: "agent", tick: NovaState::agent_tick, wake: At(|s, now| s.agent_next(now, s.frame.next_vblank(now))) },
    Ticker { name: "record", tick: NovaState::record_tick, wake: At(NovaState::record_next) },
    // A restart waiting for the agents: due on the wake that brings their
    // count to zero, or that ends a gesture, a dictation, a screenshot.
    Ticker { name: "pending restart", tick: |s, _| s.pending_restart_tick(), wake: Event },
    Ticker { name: "ipc events", tick: |s, _| s.ipc_events(), wake: Event },
    // «Программы» hears when the programs or a removal changed.
    Ticker { name: "programs", tick: |s, _| s.programs_tick(), wake: Event },
    // The Settings app hears of its section's changes, at most once a frame.
    Ticker { name: "settings watch", tick: NovaState::ipc_settings_tick, wake: At(|s, _| s.ipc_settings_due()) },
    Ticker { name: "toplevels", tick: |s, _| s.refresh_toplevels(), wake: Event },
    Ticker { name: "locker", tick: |s, _| s.check_locker(), wake: Event },
    // Only after a change of windows, outputs or what is drawn: not for a pointer that moved.
    Ticker {
        name: "space",
        tick: |s, _| {
            s.wm.refresh_space(s.frame.redraw_asked());
        },
        wake: Event,
    },
    Ticker { name: "popups", tick: |s, _| s.protocols.cleanup_popups(), wake: Event },
    Ticker { name: "idle", tick: |s, _| s.refresh_idle(), wake: Event },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tick::Wake;

    fn named(pick: fn(&Wake<NovaState>) -> bool) -> Vec<&'static str> {
        TICKERS.iter().filter(|t| pick(&t.wake)).map(|t| t.name).collect()
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = TICKERS.iter().map(|t| t.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TICKERS.len());
    }

    /// A ticker without a deadline of its own stalls until some unrelated
    /// wake if it has timed work: each one here is reviewed. Moving a
    /// ticker to `Frame` or `Event` means it truly has no deadline (it
    /// animates through the frame clock, or only takes in what woke the
    /// loop), and changes this list on purpose.
    #[test]
    fn tickers_without_a_deadline_are_reviewed() {
        assert_eq!(
            named(|w| matches!(w, Wake::Frame)),
            ["launch", "press", "recolor", "night", "dialogs", "menus", "window motion", "tab drop", "reveal", "segments", "desk slide", "control", "command bar", "minimize", "wallpaper", "spark"]
        );
        assert_eq!(
            named(|w| matches!(w, Wake::Event)),
            ["panel output", "assistants", "servers", "windows", "subscriptions", "logins", "telegram", "app looks", "layout desktops", "pending restart", "ipc events", "programs", "toplevels", "locker", "space", "popups", "idle"]
        );
    }

    #[test]
    fn order_keeps_what_later_ticks_read() {
        let at = |name| TICKERS.iter().position(|t| t.name == name).unwrap();
        assert_eq!(at("profile"), 0, "the statistics count the wake first");
        assert!(at("voice") < at("launch"));
        assert!(at("panel output") < at("shot"));
        assert!(at("spark") < at("app looks") && at("app looks") < at("agent"));
        assert_eq!(&TICKERS[TICKERS.len() - 3..].iter().map(|t| t.name).collect::<Vec<_>>(), &["space", "popups", "idle"]);
    }
}
