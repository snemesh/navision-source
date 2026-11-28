// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of the kept keyboard layouts xkb can build a keymap of: a code it
//! does not know (a hand edit of settings.json, «rus» for «ru») fails the
//! whole keymap, and with it the seat's keyboard and the session's start.

use smithay::input::keyboard::xkb;

/// `layouts` without the codes xkb knows no layout by, warning about each
/// one left out. Untouched when xkb builds no keymap at all (its data is
/// not installed): then nothing here can tell a good code from a bad one.
pub(super) fn known(layouts: &[String]) -> Vec<String> {
    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let builds = |layout: &str| xkb::Keymap::new_from_names(&ctx, "", "", layout, "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).is_some();
    if !builds("us") {
        return layouts.to_vec();
    }
    layouts
        .iter()
        .filter(|code| {
            // A comma would make one code two layouts; an empty one is xkb's default, not a choice.
            let known = !code.is_empty() && !code.contains(',') && builds(code);
            if !known {
                tracing::warn!(field = "layouts", layout = %code, "xkb knows no such keyboard layout, left out");
            }
            known
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn a_code_xkb_does_not_know_is_left_out() {
        assert_eq!(known(&codes(&["us", "rus"])), codes(&["us"]));
        assert_eq!(known(&codes(&["us", "", "ru", "us,ru"])), codes(&["us", "ru"]));
    }

    #[test]
    fn a_layout_settings_do_not_offer_stays() {
        // Not one of `LANGS`, yet a layout: a hand edit that works is kept.
        assert_eq!(known(&codes(&["us", "cz"])), codes(&["us", "cz"]));
    }
}
