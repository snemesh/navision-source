// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Smithay's X11 window managers, one per Xwayland, each known by its id.
//! The running one does the work. One whose Xwayland ended is retired:
//! its event source may still deliver what it read before the end, and
//! its clipboard transfers still in flight ask for it by id, so it stays
//! until Smithay says it is disconnected. Each is asked for by its own id,
//! never another's: X window ids of a new Xwayland may be the old one's.
//!
//! A disconnected one is dropped, but for the last one of all, which stays
//! as a stand-in until the next Xwayland's starts: a transfer that outlives
//! its window manager still finds one (and nothing of its own in it).

/// The window managers, as `(id, manager)`.
pub struct Managers<I, W> {
    running: Option<(I, W)>,
    /// Ended, and whether Smithay said it is disconnected.
    retired: Vec<(I, W, bool)>,
}

impl<I, W> Default for Managers<I, W> {
    fn default() -> Self {
        Self { running: None, retired: Vec::new() }
    }
}

impl<I: PartialEq + Copy, W> Managers<I, W> {
    /// A new Xwayland's window manager runs; stand-ins are no longer needed.
    pub fn start(&mut self, id: I, wm: W) {
        self.retire();
        self.retired.retain(|(_, _, gone)| !gone);
        self.running = Some((id, wm));
    }

    /// Its Xwayland ended: the running one is retired.
    pub fn retire(&mut self) {
        if let Some((id, wm)) = self.running.take() {
            self.retired.push((id, wm, false));
        }
    }

    /// Smithay says `id` lost its X server: dropped, unless it would leave none.
    pub fn disconnected(&mut self, id: I) {
        for entry in self.retired.iter_mut().filter(|(i, _, _)| *i == id) {
            entry.2 = true;
        }
        let last = self.running.is_none() && self.retired.len() == 1;
        if !last {
            self.retired.retain(|(i, _, gone)| !(*gone && *i == id));
        }
    }

    /// The running window manager.
    pub fn running(&mut self) -> Option<&mut W> {
        self.running.as_mut().map(|(_, wm)| wm)
    }

    #[cfg(test)]
    fn running_id(&self) -> Option<I> {
        self.running.as_ref().map(|(id, _)| *id)
    }

    /// The window manager `id`; one that is gone stands in for it with
    /// another (the running one first).
    pub fn get(&mut self, id: I) -> Option<&mut W> {
        let own = self.running.as_ref().is_some_and(|(i, _)| *i == id) || !self.retired.iter().any(|(i, _, _)| *i == id);
        if own {
            if let Some((_, wm)) = self.running.as_mut() {
                return Some(wm);
            }
        }
        let at = self.retired.iter().position(|(i, _, _)| *i == id).or(self.retired.len().checked_sub(1))?;
        Some(&mut self.retired[at].1)
    }

    /// How many are kept (running and retired).
    #[cfg(test)]
    fn kept(&self) -> usize {
        self.running.iter().count() + self.retired.len()
    }
}

#[cfg(test)]
mod tests {
    use super::Managers;

    #[test]
    fn each_is_asked_for_by_its_own_id() {
        let mut m = Managers::default();
        m.start(1, "first");
        // The first Xwayland ends; the next starts before the first's end is told.
        m.retire();
        m.start(2, "second");
        assert_eq!(m.get(1), Some(&mut "first"), "late events of the first never reach the second");
        assert_eq!(m.get(2), Some(&mut "second"));
        assert_eq!(m.running(), Some(&mut "second"));
        m.disconnected(1);
        assert_eq!(m.kept(), 1, "the dead one goes once disconnected");
        assert_eq!(m.get(1), Some(&mut "second"), "a late transfer still finds one");
    }

    #[test]
    fn the_last_dead_one_stands_in_until_the_next_starts() {
        let mut m = Managers::default();
        m.start(1, "first");
        m.retire();
        assert_eq!(m.running(), None, "nothing runs once Xwayland ended");
        m.disconnected(1);
        assert_eq!(m.get(1), Some(&mut "first"), "kept for transfers still in flight");
        m.start(2, "second");
        assert_eq!(m.kept(), 1, "dropped as the next one starts");
        assert_eq!(m.running_id(), Some(2));
    }

    #[test]
    fn a_retired_one_not_yet_disconnected_outlives_the_next_start() {
        let mut m = Managers::default();
        m.start(1, "first");
        m.start(2, "second");
        assert_eq!(m.kept(), 2, "its events may still come");
        m.disconnected(2);
        assert_eq!(m.running(), Some(&mut "second"), "the running one's end is the lifecycle's to handle");
        m.disconnected(1);
        assert_eq!(m.kept(), 1);
    }
}
