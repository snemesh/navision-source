// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keys whose press NovaOS took (a shortcut, a dialog's key): their
//! release is taken too. smithay forwards a release the filter lets
//! through even when the press never reached the client, so after
//! Alt+Enter the window under focus got a lone Enter release — and a
//! terminal or a game that acts on releases saw a key nobody gave it.

use std::collections::HashSet;

/// evdev codes pressed and taken, until their release.
#[derive(Debug, Default)]
pub struct TakenKeys(HashSet<u32>);

impl TakenKeys {
    /// A press went by: taken by NovaOS or given to the client. A press
    /// given on clears what an earlier one left (a release that went
    /// elsewhere, as to the locker).
    pub fn press(&mut self, evdev: u32, taken: bool) {
        if taken {
            self.0.insert(evdev);
        } else {
            self.0.remove(&evdev);
        }
    }

    /// A release: true when its press was taken, so it is taken as well.
    pub fn release(&mut self, evdev: u32) -> bool {
        self.0.remove(&evdev)
    }

    /// No press waits for its release any more (the lock starts).
    pub fn forget(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTER: u32 = 28;

    #[test]
    fn a_taken_press_takes_its_release_and_only_that_one() {
        let mut k = TakenKeys::default();
        k.press(ENTER, true);
        assert!(k.release(ENTER), "Alt+Enter's Enter goes up unseen");
        assert!(!k.release(ENTER), "the next release is the client's again");
        k.press(ENTER, false);
        assert!(!k.release(ENTER), "a key the client got is let go to it");
    }

    #[test]
    fn a_press_given_on_clears_a_stale_one_and_the_lock_forgets_all() {
        let mut k = TakenKeys::default();
        k.press(ENTER, true);
        // Its release went to the locker; the key is pressed again for a window.
        k.press(ENTER, false);
        assert!(!k.release(ENTER));
        k.press(ENTER, true);
        k.press(56, true);
        k.forget();
        assert!(!k.release(ENTER) && !k.release(56));
    }
}
