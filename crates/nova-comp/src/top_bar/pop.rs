// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The popovers of the top bar (the System Brain service, Wi‑Fi, Звук
//! of the left pill, the music's under its capsule): open or closed, where
//! the keyboard is on one, and what its keys do. While Wi‑Fi's or the sound's is open it holds `nova-sysd`
//! ([`crate::system`]), as the control centre does, and its clicks are the
//! control centre's ([`NovaState::control_click`]); the service's are
//! [`NovaState::agents_action`].

use crate::frame::clock::Redraw;
use crate::{chrome::control::ControlKey, state::NovaState, system::Holder};
use nova_shell_ui::{pop_items, Action, Arrow, PopItem, PopKind, PopView};
use nova_system::Change;

/// The volume moves this much per arrow on its capsule.
const NUDGE: i8 = 5;

/// An open popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pop {
    kind: PopKind,
    /// An index into [`pop_items`]; `None` until an arrow is pressed.
    ring: Option<usize>,
}

impl Pop {
    pub fn kind(&self) -> PopKind {
        self.kind
    }

    /// The item the keyboard is on.
    pub fn ring(&self) -> Option<usize> {
        self.ring
    }
}


/// The ring after `key` over `n` items, and what to do: walk, act on the
/// item, move the volume, or close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Ring(Option<usize>),
    Act(usize),
    Nudge(i8),
    Close,
}

fn step(ring: Option<usize>, key: ControlKey, items: &[PopItem]) -> Step {
    let on_volume = ring.and_then(|i| items.get(i)) == Some(&PopItem::Volume);
    match (key, ring) {
        (ControlKey::Escape, _) => Step::Close,
        (ControlKey::Arrow(Arrow::Left), Some(_)) if on_volume => Step::Nudge(-NUDGE),
        (ControlKey::Arrow(Arrow::Right), Some(_)) if on_volume => Step::Nudge(NUDGE),
        (ControlKey::Arrow(_), None) => Step::Ring((!items.is_empty()).then_some(0)),
        (ControlKey::Arrow(Arrow::Up | Arrow::Left), Some(i)) => Step::Ring(Some(i.saturating_sub(1))),
        (ControlKey::Arrow(Arrow::Down | Arrow::Right), Some(i)) => Step::Ring(Some((i + 1).min(items.len().saturating_sub(1)))),
        (ControlKey::Enter, Some(i)) => Step::Act(i),
        (ControlKey::Enter, None) => Step::Ring(None),
    }
}

impl NovaState {
    /// Opens `kind` under its icon; the same icon again closes it.
    pub fn open_pop(&mut self, kind: PopKind) {
        if self.shell.pop().is_some_and(|p| p.kind == kind) {
            return self.close_pop();
        }
        self.close_control();
        self.close_power();
        self.close_window_menu();
        *self.shell.pop_mut() = Some(Pop { kind, ring: None });
        self.ui_sound(nova_sound::Sound::Panel, 0);
        // The service's and the music's popovers need nothing of the system.
        self.system_hold(Holder::Pop, matches!(kind, PopKind::Wifi | PopKind::Sound));
        self.wifi_page();
        self.media_tick();
        self.frame.redraw(Redraw::Popover);
    }

    pub fn close_pop(&mut self) {
        if self.shell.pop_mut().take().is_some() {
            // A question of the service's popover goes with it.
            self.shell.agents_mut().service_mut().cancel();
            self.wifi_page();
            self.system_hold(Holder::Pop, false);
            self.media_tick();
            self.frame.redraw(Redraw::Popover);
        }
    }

    /// A key while a popover is open: the arrows walk its items (← and →
    /// move the volume on its capsule), Enter does one, Esc closes it.
    pub fn pop_key(&mut self, key: ControlKey) {
        let Some(pop) = self.shell.pop() else { return };
        let items = {
            let system = self.system_view();
            pop_items(&PopView { kind: pop.kind, system: &system, agents: self.shell.agents().pop(), music: self.music_view(), ring: pop.ring, sliding: false })
        };
        let ring = match step(pop.ring, key, &items) {
            Step::Close => return self.close_pop(),
            Step::Ring(ring) => ring,
            Step::Nudge(by) => {
                self.system_set(Change::VolumeStep(by));
                pop.ring
            }
            Step::Act(i) => {
                match items.get(i).cloned() {
                    Some(PopItem::Act(Action::Agents(a))) => self.agents_action(a),
                    Some(PopItem::Act(Action::Music(a))) => self.music_action(a),
                    Some(PopItem::Act(action)) => self.control_click(action),
                    _ => {}
                }
                pop.ring
            }
        };
        if let Some(p) = self.shell.pop_mut().as_mut() {
            p.ring = ring;
        }
        self.frame.redraw(Redraw::Popover);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shell_ui::SystemChange;

    #[test]
    fn keys_walk_the_items_and_move_the_volume_on_it() {
        let items = [PopItem::Act(Action::System(SystemChange::Muted(true))), PopItem::Volume, PopItem::Act(Action::System(SystemChange::Output(61)))];
        let down = ControlKey::Arrow(Arrow::Down);
        assert_eq!(step(None, down, &items), Step::Ring(Some(0)), "the first arrow shows the ring");
        assert_eq!(step(Some(0), down, &items), Step::Ring(Some(1)));
        assert_eq!(step(Some(1), ControlKey::Arrow(Arrow::Right), &items), Step::Nudge(5), "→ on the volume turns it up");
        assert_eq!(step(Some(1), ControlKey::Arrow(Arrow::Left), &items), Step::Nudge(-5));
        assert_eq!(step(Some(2), down, &items), Step::Ring(Some(2)), "it stops at the last");
        assert_eq!(step(Some(2), ControlKey::Enter, &items), Step::Act(2));
        assert_eq!(step(None, ControlKey::Enter, &items), Step::Ring(None));
        assert_eq!(step(Some(1), ControlKey::Escape, &items), Step::Close);
        assert_eq!(step(None, down, &[]), Step::Ring(None), "nothing to walk");
    }
}
