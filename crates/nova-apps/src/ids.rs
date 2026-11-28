// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wayland app ids NovaOS knows apps by.

/// Wayland app ids of the browsers the dock's "Браузер" stands for.
pub(crate) const BROWSERS: &[&str] = &["google-chrome", "chromium", "chromium-browser", "firefox"];

/// Wayland app ids of the dock's "Терминал" (NovaOS terminals are
/// `nova-term-<session>`, see [`base_app_id`]).
pub(crate) const TERMINALS: &[&str] = &["foot", "footclient"];

/// Wayland app ids of Claude Desktop: its Linux package names its windows
/// `com.anthropic.Claude` (`StartupWMClass` of its .desktop file).
pub(crate) const CLAUDE: &[&str] = &["com.anthropic.Claude", "claude", "Claude", "claude-desktop", "com.anthropic.claudefordesktop"];

/// Wayland app ids of NovaOS's own apps in the dock.
pub(crate) const FILES: &[&str] = &["nova-files"];
pub(crate) const EDITOR: &[&str] = &["nova-editor"];
pub(crate) const SETTINGS: &[&str] = &["nova-settings"];
pub(crate) const BRAIN: &[&str] = &["nova-brain"];
pub(crate) const PROGRAMS: &[&str] = &["nova-programs"];
pub(crate) const MONITOR: &[&str] = &["nova-monitor"];

/// NovaOS terminals (`scripts/nova-term`) are foot windows named
/// `nova-term-<session>`; everywhere else they count as plain foot.
pub fn base_app_id(app_id: &str) -> &str {
    if app_id.starts_with("nova-term-") { "foot" } else { app_id }
}

/// Terminal emulators get the dark frame and terminal key mapping.
pub fn is_terminal(app_id: &str) -> bool {
    matches!(base_app_id(app_id), "foot" | "footclient" | "org.codeberg.dnkl.foot" | "kitty" | "Alacritty" | "org.wezfurlong.wezterm")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_terminals_are_still_terminals() {
        assert!(is_terminal("footclient"));
        assert!(is_terminal("nova-term-3"), "kept terminals are still terminals");
        assert_eq!(base_app_id("nova-term-3"), "foot");
        assert!(!is_terminal("google-chrome"));
    }
}
