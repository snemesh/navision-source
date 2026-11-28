// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of the dock's own entries stands for a window, and which launch
//! command of the dock a window answers.

use crate::ids::{base_app_id, BRAIN, BROWSERS, CLAUDE, EDITOR, FILES, MONITOR, PROGRAMS, SETTINGS, TERMINALS};

/// An entry of the dock that has an icon of its own and claims the windows
/// of its apps (Nova, the System Brain chat, is one too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEntry {
    Files,
    Browser,
    Terminal,
    Claude,
    Editor,
    /// «Мониторинг», on a desktop of its own.
    Monitor,
    Settings,
    Brain,
    /// «Программы», the grid at the dock's end.
    Programs,
}

impl DockEntry {
    /// Every entry, in the order a window is matched against them.
    pub const ALL: [DockEntry; 9] = [
        DockEntry::Files,
        DockEntry::Browser,
        DockEntry::Terminal,
        DockEntry::Claude,
        DockEntry::Editor,
        DockEntry::Monitor,
        DockEntry::Settings,
        DockEntry::Brain,
        DockEntry::Programs,
    ];

    /// The Wayland app ids whose windows it claims.
    pub fn app_ids(self) -> &'static [&'static str] {
        match self {
            DockEntry::Files => FILES,
            DockEntry::Browser => BROWSERS,
            DockEntry::Terminal => TERMINALS,
            DockEntry::Claude => CLAUDE,
            DockEntry::Editor => EDITOR,
            DockEntry::Monitor => MONITOR,
            DockEntry::Settings => SETTINGS,
            DockEntry::Brain => BRAIN,
            DockEntry::Programs => PROGRAMS,
        }
    }

    /// Whether it stands for the windows of `app_id`.
    pub fn claims(self, app_id: &str) -> bool {
        self.app_ids().contains(&base_app_id(app_id))
    }

    /// The entry that stands for the windows of `app_id`, if the dock has
    /// one of its own for them. `None` for a window without an app id.
    pub fn of(app_id: &str) -> Option<DockEntry> {
        let id = base_app_id(app_id);
        Self::ALL.into_iter().find(|e| e.app_ids().contains(&id))
    }
}

/// Whether a window with `app_id` is one the dock's `Action::Launch(cmd)`
/// opens ("browser", "terminal", "claude").
pub fn launched_by(cmd: &str, app_id: &str) -> bool {
    let ids = match cmd {
        "browser" => BROWSERS,
        "terminal" => TERMINALS,
        "claude" => CLAUDE,
        _ => &[],
    };
    ids.contains(&base_app_id(app_id))
}

/// App ids whose looks the dock's own programs wear (its browser and
/// Claude wear the icon their .desktop file gives; the terminal keeps
/// NovaOS's glyph): the compositor looks for them from the start, and
/// keeps them.
pub fn dock_looks() -> impl Iterator<Item = &'static str> {
    [BROWSERS, CLAUDE].into_iter().flatten().copied()
}

/// Whether the dock has an icon of its own for the windows of `app_id`.
/// Any other app with a window gets an icon after a separator, made from
/// its .desktop file.
pub fn dock_claims(app_id: &str) -> bool {
    DockEntry::of(app_id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_and_terminals_answer_their_launch_commands() {
        assert!(launched_by("claude", "com.anthropic.Claude"));
        assert!(launched_by("terminal", "nova-term-3"));
        assert!(!launched_by("claude", "nova-brain"));
        assert!(launched_by("browser", "firefox"));
        assert!(!launched_by("files", "nova-files"), "only dock launch commands");
    }

    #[test]
    fn every_window_finds_the_entry_that_stands_for_it() {
        let tg = "org.telegram.desktop._d21aaf162271f749c45c72beab4e2b7c";
        assert!(dock_claims("nova-term-2") && dock_claims("com.anthropic.Claude") && dock_claims("nova-brain") && !dock_claims(tg));
        assert_eq!(DockEntry::of("foot"), Some(DockEntry::Terminal));
        assert_eq!(DockEntry::of("nova-term-7"), Some(DockEntry::Terminal));
        assert_eq!(DockEntry::of("google-chrome"), Some(DockEntry::Browser));
        assert_eq!(DockEntry::of("nova-files"), Some(DockEntry::Files));
        assert_eq!(DockEntry::of("nova-brain"), Some(DockEntry::Brain));
        assert_eq!(DockEntry::of("nova-monitor"), Some(DockEntry::Monitor));
        assert_eq!(DockEntry::of(tg), None);
        assert_eq!(DockEntry::of(""), None);
        assert!(dock_looks().any(|id| id == "com.anthropic.Claude") && !dock_looks().any(|id| id == "nova-files" || id == "foot"));
    }
}
