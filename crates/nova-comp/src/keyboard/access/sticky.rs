// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sticky keys (XKB AccessX StickyKeys, macOS «Залипание клавиш»): ⇧, ⌃,
//! ⌥ and ⌘ pressed one after another instead of held together. A modifier
//! tapped alone *latches*: it stays down for the next key and goes up after
//! it. Tapped again while latched it *locks* (when «Двойное нажатие
//! закрепляет» is on, else the second tap lets it go), and the third tap
//! lets it go.
//!
//! The transitions are mutter's (`meta-keyboard-a11y.c`,
//! `handle_stickykeys_press/release`), which are the X server's AccessX.
//! Mutter writes the latched and locked masks into its xkb state; here a
//! latched modifier is simply a press whose release is held back until
//! the next key has gone by. xkb, smithay's modifier events, the shell's
//! shortcuts and macOS mode (which follows the physical ⌘) see one and the
//! same modifier held, and nothing has to be written into xkb behind
//! smithay's back.
//!
//! Pure: keys in, keys out. No clock: nothing here waits.

/// A modifier, whichever of its two keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Ctrl,
    Shift,
    Alt,
    Logo,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Ctrl, Kind::Alt, Kind::Shift, Kind::Logo];

    /// The modifier an evdev key is, if it is one. Caps Lock locks itself.
    pub fn of(evdev: u32) -> Option<Kind> {
        match evdev {
            29 | 97 => Some(Kind::Ctrl),
            42 | 54 => Some(Kind::Shift),
            56 | 100 => Some(Kind::Alt),
            125 | 126 => Some(Kind::Logo),
            _ => None,
        }
    }
}

/// How a modifier sticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stuck {
    /// Down for the next key; `key` is the one whose release is held back.
    Latched { key: u32 },
    /// Down until it is tapped again.
    Locked { key: u32 },
}

impl Stuck {
    fn key(self) -> u32 {
        match self {
            Stuck::Latched { key } | Stuck::Locked { key } => key,
        }
    }
}

/// A modifier key physically down.
#[derive(Debug, Clone, Copy)]
struct Down {
    key: u32,
    kind: Kind,
    /// Another key went down while it was held: a chord, not a tap.
    used: bool,
    /// Its press was not passed on: the modifier was already stuck down.
    swallowed: bool,
}

/// What a key event becomes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// Keys to pass on, in order: (evdev, pressed).
    pub keys: Vec<(u32, bool)>,
    /// A modifier was tapped: it latched, locked or let go.
    pub tapped: bool,
}

/// Sticky keys' state.
#[derive(Debug, Default)]
pub struct Sticky {
    /// What sticks, by kind (at most four).
    stuck: Vec<(Kind, Stuck)>,
    /// Modifier keys physically down.
    down: Vec<Down>,
    /// The key that carries the latched modifiers: they go up after it.
    carrier: Option<u32>,
}

impl Sticky {
    /// A key, `lock`: a second tap locks the modifier.
    pub fn key(&mut self, evdev: u32, pressed: bool, lock: bool) -> Out {
        let mut out = Out::default();
        match (Kind::of(evdev), pressed) {
            (Some(kind), true) => {
                let swallowed = self.stuck_of(kind).is_some();
                if !swallowed {
                    out.keys.push((evdev, true));
                }
                self.down.retain(|d| d.key != evdev);
                self.down.push(Down { key: evdev, kind, used: false, swallowed });
            }
            (Some(_), false) => self.modifier_up(evdev, lock, &mut out),
            (None, true) => {
                for d in &mut self.down {
                    d.used = true;
                }
                // Another key while one carries the latch: the latch was
                // that one's alone.
                if self.carrier.is_some() {
                    self.unlatch(&mut out);
                }
                out.keys.push((evdev, true));
                if self.stuck.iter().any(|(_, s)| matches!(s, Stuck::Latched { .. })) {
                    self.carrier = Some(evdev);
                }
            }
            (None, false) => {
                out.keys.push((evdev, false));
                if self.carrier == Some(evdev) {
                    self.unlatch(&mut out);
                }
            }
        }
        out
    }

    fn modifier_up(&mut self, evdev: u32, lock: bool, out: &mut Out) {
        let Some(i) = self.down.iter().position(|d| d.key == evdev) else {
            // Pressed before sticky keys came on, or released by `off`.
            out.keys.push((evdev, false));
            return;
        };
        let d = self.down.swap_remove(i);
        let stuck = self.stuck_of(d.kind);
        if d.used {
            // A chord: the key goes up as usual, unless the stuck one
            // (now let go by the carrier) took its press.
            if !d.swallowed && stuck.map(Stuck::key) != Some(evdev) {
                out.keys.push((evdev, false));
            }
            return;
        }
        out.tapped = true;
        match stuck {
            None => self.stuck.push((d.kind, Stuck::Latched { key: evdev })),
            Some(Stuck::Latched { key }) if lock => self.set(d.kind, Some(Stuck::Locked { key })),
            Some(s) => {
                self.set(d.kind, None);
                out.keys.push((s.key(), false));
                if self.carrier.is_some() && !self.stuck.iter().any(|(_, s)| matches!(s, Stuck::Latched { .. })) {
                    self.carrier = None;
                }
            }
        }
    }

    /// The latched modifiers go up; locked ones stay.
    fn unlatch(&mut self, out: &mut Out) {
        self.carrier = None;
        self.stuck.retain(|(_, s)| match s {
            Stuck::Latched { key } => {
                out.keys.push((*key, false));
                false
            }
            Stuck::Locked { .. } => true,
        });
    }

    fn stuck_of(&self, kind: Kind) -> Option<Stuck> {
        self.stuck.iter().find(|(k, _)| *k == kind).map(|(_, s)| *s)
    }

    fn set(&mut self, kind: Kind, to: Option<Stuck>) {
        self.stuck.retain(|(k, _)| *k != kind);
        if let Some(s) = to {
            self.stuck.push((kind, s));
        }
    }

    /// Sticky keys go off: every stuck modifier goes up (the keys to pass
    /// on), and the keys held whose press was not passed on (their
    /// releases are to be dropped).
    pub fn off(&mut self) -> (Vec<(u32, bool)>, Vec<u32>) {
        let keys = self.stuck.drain(..).map(|(_, s)| (s.key(), false)).collect();
        let eaten = self.down.drain(..).filter(|d| d.swallowed).map(|d| d.key).collect();
        self.carrier = None;
        (keys, eaten)
    }

    /// What sticks now, in the order macOS shows them (⌃ ⌥ ⇧ ⌘), and
    /// whether each is locked.
    pub fn shown(&self) -> Vec<(Kind, bool)> {
        let mut v: Vec<(Kind, bool)> = self.stuck.iter().map(|(k, s)| (*k, matches!(s, Stuck::Locked { .. }))).collect();
        v.sort_by_key(|(k, _)| Kind::ALL.iter().position(|a| a == k));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT: u32 = 42;
    const RSHIFT: u32 = 54;
    const CTRL: u32 = 29;
    const CMD: u32 = 125;
    const A: u32 = 30;
    const B: u32 = 48;
    const C: u32 = 46;

    fn tap(s: &mut Sticky, k: u32) -> Vec<(u32, bool)> {
        let mut keys = s.key(k, true, true).keys;
        keys.extend(s.key(k, false, true).keys);
        keys
    }

    #[test]
    fn a_tapped_modifier_latches_for_the_next_key_only() {
        let mut s = Sticky::default();
        assert_eq!(tap(&mut s, SHIFT), vec![(SHIFT, true)], "its release is held back");
        assert_eq!(s.shown(), vec![(Kind::Shift, false)]);
        assert_eq!(tap(&mut s, A), vec![(A, true), (A, false), (SHIFT, false)], "A, then Shift up");
        assert!(s.shown().is_empty());
        assert_eq!(tap(&mut s, B), vec![(B, true), (B, false)], "the next one is as typed");
    }

    #[test]
    fn two_taps_lock_and_the_third_lets_go() {
        let mut s = Sticky::default();
        tap(&mut s, SHIFT);
        assert_eq!(tap(&mut s, SHIFT), vec![], "already down: nothing goes on");
        assert_eq!(s.shown(), vec![(Kind::Shift, true)]);
        assert_eq!(tap(&mut s, A), vec![(A, true), (A, false)]);
        assert_eq!(tap(&mut s, B), vec![(B, true), (B, false)], "locked stays down");
        assert_eq!(tap(&mut s, RSHIFT), vec![(SHIFT, false)], "the other Shift lets go the one that is down");
        assert!(s.shown().is_empty());
    }

    #[test]
    fn without_locking_the_second_tap_lets_go() {
        let mut s = Sticky::default();
        s.key(SHIFT, true, false);
        s.key(SHIFT, false, false);
        s.key(SHIFT, true, false);
        let out = s.key(SHIFT, false, false);
        assert_eq!(out.keys, vec![(SHIFT, false)]);
        assert!(out.tapped && s.shown().is_empty());
    }

    #[test]
    fn modifiers_one_after_another_make_a_chord() {
        // ⌘, then ⇧, then 5: ⇧⌘5.
        let mut s = Sticky::default();
        tap(&mut s, CMD);
        tap(&mut s, SHIFT);
        assert_eq!(s.shown(), vec![(Kind::Shift, false), (Kind::Logo, false)]);
        let keys = tap(&mut s, 6);
        assert_eq!(&keys[..2], &[(6, true), (6, false)]);
        let mut up = keys[2..].to_vec();
        up.sort();
        assert_eq!(up, vec![(SHIFT, false), (CMD, false)]);
    }

    #[test]
    fn a_held_modifier_still_works_as_usual() {
        let mut s = Sticky::default();
        assert_eq!(s.key(CTRL, true, true).keys, vec![(CTRL, true)]);
        assert_eq!(tap(&mut s, C), vec![(C, true), (C, false)]);
        let out = s.key(CTRL, false, true);
        assert_eq!(out.keys, vec![(CTRL, false)], "a chord: no latch");
        assert!(!out.tapped && s.shown().is_empty());
    }

    #[test]
    fn a_second_key_before_the_first_is_up_ends_the_latch() {
        let mut s = Sticky::default();
        tap(&mut s, SHIFT);
        assert_eq!(s.key(A, true, true).keys, vec![(A, true)]);
        assert_eq!(s.key(B, true, true).keys, vec![(SHIFT, false), (B, true)], "B is not shifted");
        assert_eq!(s.key(A, false, true).keys, vec![(A, false)]);
        assert_eq!(s.key(B, false, true).keys, vec![(B, false)]);
    }

    #[test]
    fn holding_the_latched_modifier_through_a_key_lets_it_go_once() {
        let mut s = Sticky::default();
        tap(&mut s, SHIFT);
        assert_eq!(s.key(SHIFT, true, true).keys, vec![], "already down");
        assert_eq!(tap(&mut s, A), vec![(A, true), (A, false), (SHIFT, false)]);
        assert_eq!(s.key(SHIFT, false, true).keys, vec![], "its release went with A");
    }

    #[test]
    fn going_off_lets_every_stuck_modifier_go() {
        let mut s = Sticky::default();
        tap(&mut s, SHIFT);
        tap(&mut s, SHIFT);
        tap(&mut s, CTRL);
        s.key(RSHIFT, true, true);
        let (mut up, eaten) = s.off();
        up.sort();
        assert_eq!(up, vec![(CTRL, false), (SHIFT, false)]);
        assert_eq!(eaten, vec![RSHIFT], "held, its press not passed on");
        assert!(s.shown().is_empty());
        assert_eq!(s.key(SHIFT, false, true).keys, vec![(SHIFT, false)], "a stray release goes on");
    }
}
