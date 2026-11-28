// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Terminal windows by their session: `scripts/nova-term` names a window
//! `nova-term-<session>` after the `nova-keeper` session it shows, and a
//! terminal reopened after a restart (`nova-term --restore`) is known by it
//! ([`crate::session::layout_snapshot`] puts it back where it was).

/// The session of a terminal window's app id.
pub fn session(app_id: &str) -> Option<&str> {
    app_id.strip_prefix("nova-term-").filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_known_by_its_session() {
        assert_eq!(session("nova-term-3"), Some("3"));
        assert_eq!(session("nova-term-"), None);
        assert_eq!(session("foot"), None);
    }
}
