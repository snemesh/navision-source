// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! New tabs coming in, as the compositor times them: a terminal asked for
//! by ⌘T joins its window behind the tab shown ([`Command::JoinTabsBehind`]),
//! a drop of glass flies from the «+» to its tab, and once both the drop is
//! over the tab and the terminal has drawn, the tab is shown and its screen
//! opens over the one before. The timing is `nova_shell_live::tab_drops`'s,
//! shared with Remote Navision's client, which hears both moments as window
//! starts ([`Start::TabDrop`], [`Start::TabShown`], [`Start::TabReveal`]); how each moment looks
//! is `nova_shell_ui::TabDrop`'s; the screen's circle is drawn with the
//! window's content (`render::content`).
//!
//! Nothing ticks while no tab comes; a drop whose terminal never draws
//! rests over its tab, still, until the terminal or its window goes.

use crate::frame::clock::Motion;
use crate::state::NovaState;
use nova_core::{Command, Desktop, WindowId};
use nova_shell_live::tab_drops;
use nova_shell_live::windows::Start;
use nova_shell_ui::TabDrop;

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// the drop and the new tab's screen opening in a circle are drawn there ([`Start::TabReveal`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "tab_reveal" };

/// The tabs, in order, of the window `id` is a tab of, on desktop `d`.
fn tabs_on(d: &Desktop) -> impl Fn(WindowId) -> Option<Vec<WindowId>> + '_ {
    |id| d.tabs(id).map(|(ids, _)| ids.to_vec())
}

#[derive(Default)]
pub struct TabDrops {
    drops: tab_drops::TabDrops,
    last: Option<std::time::Instant>,
}

impl TabDrops {
    /// How the tab bar of window `id` shows a tab coming in, if one does.
    pub fn look(&self, id: WindowId, d: &Desktop) -> Option<TabDrop> {
        self.drops.look(id, &tabs_on(d))
    }

    /// Whether `id` is a new tab not shown yet: it shows itself when its
    /// time comes, not when its app asks to be.
    pub fn waiting(&self, id: WindowId) -> bool {
        self.drops.waiting(id)
    }
}

impl NovaState {
    /// Tab `to` joined behind `from`, the tab shown: its drop flies, here
    /// and on a Remote Navision client.
    pub fn tab_drop_start(&mut self, from: WindowId, to: WindowId) {
        self.tab_drops.drops.start(from, to, self.settings.motion());
        self.window_motion.note(Start::TabDrop { from, to });
    }

    /// After dispatch: a new tab whose terminal has drawn and whose drop is
    /// over it is shown, and the drops move on.
    pub fn tab_drop_tick(&mut self, now: std::time::Instant) {
        if self.tab_drops.drops.is_empty() {
            self.tab_drops.last = None;
            return;
        }
        let motion = self.settings.motion();
        let due = self.tab_drops.drops.due(&tabs_on(self.wm.desktop()));
        for to in due {
            if self.wm.window(to).is_some_and(crate::xwayland::drawn) {
                self.exec(Command::SelectTab(to));
                self.tab_drops.drops.shown(to, motion);
                self.window_motion.note(Start::TabShown(to));
                self.window_motion.note(Start::TabReveal { id: to });
            }
        }
        let dt = nova_anim::clock::since(self.tab_drops.last, now);
        self.tab_drops.last = Some(now);
        let moving = self.tab_drops.drops.step(dt, &tabs_on(self.wm.desktop()));
        let d = self.wm.desktop();
        let outputs: Vec<_> = self.tab_drops.drops.windows().filter_map(|id| d.window(id).map(|w| w.output)).collect();
        let at = self.outputs_where(outputs);
        self.frame.animate_on(Motion::TabDrop, at, moving);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, Rect};

    #[test]
    fn a_drop_reads_the_tabs_of_the_desktop() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut d = Desktop::new(LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen, gap: 10.0, min_size: (320.0, 200.0) }, 3);
        let (a, _) = d.open("a", "foot", Some((800.0, 500.0)));
        let (b, _) = d.open("b", "foot", None);
        d.apply(Command::JoinTabsBehind { id: b, into: a });
        let mut drops = TabDrops::default();
        drops.drops.start(a, b, true);
        let look = drops.look(a, &d).expect("the frame shows it");
        assert_eq!((look.from, look.to, look.shown), (0, 1, None));
        assert!(drops.waiting(b) && !drops.waiting(a));
    }

    /// T61: the new tab's screen opening in a circle is the client's
    /// (inventory #28): it moves it with the shared circle when it asks
    /// for `Draws.tab_reveal`.
    #[test]
    fn t61_the_tab_reveal_is_on_the_client() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "tab_reveal" }, "the tab drop with its circle is on the client");
    }
}
