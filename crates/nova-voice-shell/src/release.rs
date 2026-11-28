// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When text waiting for Ctrl+V may go: the target still focused, the
//! modifiers released.
use std::time::{Duration, Instant};

/// How long the text waits for Ctrl, Shift, Alt and ⌘ to come up.
const RELEASE_WAIT: Duration = Duration::from_secs(3);

/// What to do with text waiting for Ctrl+V while modifiers may be held.
#[derive(Debug, PartialEq)]
pub enum Release {
    Wait,
    Paste,
    /// Modifiers stayed down too long: the clipboard only.
    Clipboard,
}
pub fn release_wait(held: bool, ready: Instant, now: Instant) -> Release {
    if !held {
        Release::Paste
    } else if now.saturating_duration_since(ready) >= RELEASE_WAIT {
        Release::Clipboard
    } else {
        Release::Wait
    }
}

// A lost destination must never match an absent keyboard focus.
pub fn can_deliver<T: PartialEq>(target: Option<&T>, focus: Option<&T>, grabbed: bool) -> bool {
    target.is_some() && target == focus && !grabbed
}

#[cfg(test)]
mod tests {
    use super::{can_deliver, release_wait, Release, RELEASE_WAIT};
    use std::time::{Duration, Instant};

    #[test]
    fn transcript_requires_original_live_focus() {
        assert!(can_deliver(Some(&1), Some(&1), false));
        assert!(!can_deliver(Some(&1), Some(&2), false));
        assert!(!can_deliver(Some(&1), None, false));
        assert!(!can_deliver::<u32>(None, None, false));
        assert!(!can_deliver(None, Some(&1), false));
        assert!(!can_deliver(Some(&1), Some(&1), true));
    }

    #[test]
    fn stuck_modifier_leaves_text_in_clipboard() {
        let ready = Instant::now();
        assert_eq!(release_wait(false, ready, ready), Release::Paste);
        assert_eq!(release_wait(true, ready, ready + Duration::from_secs(1)), Release::Wait);
        // Released late, but in time: still pasted.
        assert_eq!(release_wait(false, ready, ready + Duration::from_millis(2900)), Release::Paste);
        assert_eq!(release_wait(true, ready, ready + RELEASE_WAIT), Release::Clipboard);
    }
}
