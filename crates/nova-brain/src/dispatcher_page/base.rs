// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an unsaved text was written over: the saved text the edit started
//! from. A save over a text that changed since — the Dispatcher wrote a
//! lesson, another window saved, a kept draft was restored over a newer
//! text — is a conflict shown with both texts, never a silent overwrite
//! (#1720). The service's revision check cannot see it: the window sends
//! the revision of the snapshot it holds now, which is the newer one.

/// The saved texts the rules' and the project instructions' edits started from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bases {
    pub rules: Option<String>,
    pub project: Option<String>,
}

/// The saved text `saved` came: an edit not under way (`dirty` false), or
/// one whose start is unknown, starts from it.
pub fn loaded(base: &mut Option<String>, saved: &str, dirty: bool) {
    if !dirty || base.is_none() {
        *base = Some(saved.to_string());
    }
}

/// The edit started from a text other than `saved`: someone changed it meanwhile.
pub fn moved(base: Option<&str>, saved: &str) -> bool {
    base.is_some_and(|b| b != saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_keeps_the_text_it_started_from_until_it_is_saved() {
        let mut base = None;
        loaded(&mut base, "v1", true);
        assert_eq!(base.as_deref(), Some("v1"), "an unknown start is the text here now");
        loaded(&mut base, "v2", true);
        assert_eq!(base.as_deref(), Some("v1"), "a newer text under an edit is not its start");
        assert!(moved(base.as_deref(), "v2") && !moved(base.as_deref(), "v1") && !moved(None, "v2"));
        loaded(&mut base, "v2", false);
        assert_eq!(base.as_deref(), Some("v2"));
    }
}
