// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! New tabs coming in, timed: a drop of glass flies from the «+» to its
//! tab, and once the tab is shown its screen opens over the one before.
//! How each moment looks is `nova_shell_ui::TabDrop`'s; when a tab is
//! shown is its owner's (the compositor shows it once the drop is over it
//! and its terminal has drawn, `nova-comp/src/windows/tabs/drop.rs`;
//! Remote Navision's client when the server says,
//! `nova-remote-client/src/local/windows.rs`). Nothing here moves while
//! no tab comes.

use nova_core::WindowId;
use nova_shell_ui::TabDrop;

/// With less motion: the tab shows as soon as it may, its screen at once.
pub const AT_ONCE: f32 = 60.0;

/// The tabs, in order, of the window `id` is a tab of.
pub type TabsOf<'a> = &'a dyn Fn(WindowId) -> Option<Vec<WindowId>>;

struct Coming {
    /// The tab shown when it was asked for.
    from: WindowId,
    /// The new tab.
    to: WindowId,
    at: f32,
    shown: Option<f32>,
}

impl Coming {
    fn look(&self, tabs: TabsOf) -> Option<TabDrop> {
        let ids = tabs(self.to)?;
        let from = ids.iter().position(|w| *w == self.from)?;
        let to = ids.iter().position(|w| *w == self.to)?;
        Some(TabDrop { from, to, from_id: self.from, at: self.at, shown: self.shown })
    }
}

#[derive(Default)]
pub struct TabDrops {
    coming: Vec<Coming>,
}

impl TabDrops {
    /// Tab `to` joined behind `from`, the tab shown; `motion`: with its drop.
    pub fn start(&mut self, from: WindowId, to: WindowId, motion: bool) {
        self.coming.retain(|c| c.to != from && c.from != from);
        let at = if motion { 0.0 } else { AT_ONCE };
        self.coming.push(Coming { from, to, at, shown: None });
    }

    /// How the tab bar of window `id` shows a tab coming in, if one does.
    pub fn look(&self, id: WindowId, tabs: TabsOf) -> Option<TabDrop> {
        self.coming.iter().find(|c| c.to == id || c.from == id).and_then(|c| c.look(tabs))
    }

    /// Whether `id` is a new tab not shown yet.
    pub fn waiting(&self, id: WindowId) -> bool {
        self.coming.iter().any(|c| c.to == id && c.shown.is_none())
    }

    /// The new tabs waiting to be shown whose drop is over them.
    pub fn due(&self, tabs: TabsOf) -> Vec<WindowId> {
        self.coming.iter().filter(|c| c.shown.is_none() && c.look(tabs).is_some_and(|l| l.over_tab())).map(|c| c.to).collect()
    }

    /// Tab `to` is shown now; `motion`: its screen opens.
    pub fn shown(&mut self, to: WindowId, motion: bool) {
        if let Some(c) = self.coming.iter_mut().find(|c| c.to == to) {
            c.shown = Some(if motion { 0.0 } else { AT_ONCE });
        }
    }

    /// Time runs on by `dt` s; drops whose tabs left go, and so do those
    /// done. Whether anything is seen to move.
    pub fn step(&mut self, dt: f32, tabs: TabsOf) -> bool {
        self.coming.retain(|c| c.look(tabs).is_some_and(|l| !l.done()));
        let mut moving = false;
        for c in &mut self.coming {
            // A drop resting over a tab whose terminal has not drawn is still.
            moving |= c.look(tabs).is_some_and(|l| l.moving());
            c.at += dt;
            c.shown = c.shown.map(|s| s + dt);
        }
        moving
    }

    /// The windows whose frames a drop changes.
    pub fn windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.coming.iter().flat_map(|c| [c.from, c.to])
    }

    pub fn is_empty(&self) -> bool {
        self.coming.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);

    fn tabs(id: WindowId) -> Option<Vec<WindowId>> {
        [A, B].contains(&id).then(|| vec![A, B])
    }

    #[test]
    fn a_drop_flies_rests_over_its_tab_and_goes_once_the_screen_opened() {
        let mut drops = TabDrops::default();
        drops.start(A, B, true);
        let look = drops.look(A, &tabs).expect("the frame shows it");
        assert_eq!((look.from, look.to, look.shown), (0, 1, None));
        assert!(drops.due(&tabs).is_empty(), "not over its tab yet");
        assert!(drops.step(0.1, &tabs), "it flies");
        for _ in 0..10 {
            drops.step(0.1, &tabs);
        }
        assert_eq!(drops.due(&tabs), vec![B], "over its tab, waiting for the terminal");
        assert!(drops.waiting(B) && !drops.waiting(A), "it shows itself, not when asked to");
        assert!(!drops.step(0.1, &tabs), "resting there, still");
        drops.shown(B, true);
        assert!(!drops.waiting(B));
        assert!(drops.step(0.1, &tabs), "the screen opens");
        for _ in 0..10 {
            drops.step(0.1, &tabs);
        }
        assert!(drops.is_empty(), "done");
    }

    #[test]
    fn with_less_motion_the_tab_shows_as_soon_as_it_drew() {
        let mut drops = TabDrops::default();
        drops.start(A, B, false);
        assert_eq!(drops.due(&tabs), vec![B]);
        drops.shown(B, false);
        drops.step(0.0, &tabs);
        drops.step(0.0, &tabs);
        assert!(drops.is_empty());
    }

    #[test]
    fn a_drop_whose_tabs_left_goes() {
        let mut drops = TabDrops::default();
        drops.start(WindowId(7), WindowId(8), true);
        assert!(!drops.step(0.1, &tabs) && drops.is_empty());
    }
}
