// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which windows the compositor glides the wheel for, as data: not for
//! apps that animate a notch themselves (they would animate it twice, and
//! later), not for X11 clients (Xwayland turns the notches back into
//! button clicks at each whole 120), not for a fullscreen window (games
//! count notches and want them at once).

/// App ids of programs that animate a notch of the wheel by themselves:
/// Chromium and the browsers and Electron apps built on it, Firefox and
/// its kin, and NovaOS's own apps (`nova_app::scroll`). An id matches a
/// row equal to it or starting with it and a `-` or `.`
/// (`google-chrome` matches `google-chrome-beta`). Ids are compared
/// without regard to case: Electron apps name themselves either way.
const OWN_ANIMATION: &[&str] = &[
    // Chromium and the browsers on it.
    "google-chrome",
    "chromium",
    "chromium-browser",
    "brave-browser",
    "microsoft-edge",
    "vivaldi",
    "opera",
    "yandex-browser",
    // Electron.
    "electron",
    "code",
    "code-oss",
    "codium",
    "cursor",
    "discord",
    "slack",
    "obsidian",
    "signal",
    "spotify",
    "teams-for-linux",
    "element",
    "1password",
    "claude",
    // Firefox and its kin (`general.smoothScroll`).
    "firefox",
    "org.mozilla.firefox",
    "librewolf",
    "thunderbird",
    "org.mozilla.thunderbird",
    // NovaOS's own apps.
    "nova",
];

/// What the rules need to know of the window under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Target<'a> {
    pub app_id: &'a str,
    pub x11: bool,
    pub fullscreen: bool,
}

/// Whether a notch over `target` glides; `None`: no window (a panel of
/// another program), which glides.
pub fn glides(target: Option<Target>) -> bool {
    let Some(t) = target else { return true };
    !t.x11 && !t.fullscreen && !animates_itself(t.app_id)
}

fn animates_itself(app_id: &str) -> bool {
    let id = app_id.to_ascii_lowercase();
    OWN_ANIMATION.iter().any(|row| {
        id.strip_prefix(row).is_some_and(|rest| rest.is_empty() || rest.starts_with('-') || rest.starts_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(app_id: &str) -> Option<Target<'_>> {
        Some(Target { app_id, ..Target::default() })
    }

    #[test]
    fn toolkits_that_jump_glide() {
        for id in ["org.gnome.TextEditor", "foot", "footclient", "org.telegram.desktop", "gedit", "", "codeblocks"] {
            assert!(glides(app(id)), "{id}");
        }
        assert!(glides(None), "another program's panel");
    }

    #[test]
    fn apps_that_animate_themselves_do_not() {
        for id in ["google-chrome", "Google-chrome", "google-chrome-beta", "chromium-browser", "code", "Code", "firefox", "org.mozilla.firefox", "nova-files", "nova.editor", "Slack"] {
            assert!(!glides(app(id)), "{id}");
        }
    }

    #[test]
    fn x11_and_fullscreen_do_not() {
        assert!(!glides(Some(Target { app_id: "gedit", x11: true, fullscreen: false })));
        assert!(!glides(Some(Target { app_id: "gedit", x11: false, fullscreen: true })));
    }
}
