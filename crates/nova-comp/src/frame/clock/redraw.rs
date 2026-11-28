// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Why the whole scene is drawn again: every place that changes what is on
//! screen asks for a frame through [`super::FrameClock::redraw`] with one of
//! these, so a search for `Redraw::Dock` finds everything that wakes a frame
//! for the dock, and `NOVA_PROFILE` counts frames by the first cause of
//! their pass («scene marked by [dock 3, windows 1]»).

/// What changed on screen. One per subsystem that draws, not per call: the
/// profile names where to look, the code says what exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    /// A motion came to rest or began ([`super::FrameClock::animate`]).
    Motion,
    /// Windows opened, closed, moved, were focused or tiled; layer surfaces.
    Windows,
    /// What is under the pointer, or a cursor the backend does not draw itself.
    Pointer,
    /// The keyboard changed something shown (held ⌘, a layout).
    Keys,
    Dock,
    /// A popover of the top bar.
    Popover,
    Toast,
    /// The indicator of a key ([`crate::chrome::hud`]).
    Hud,
    /// A glass button pressed ([`crate::chrome::press`]).
    Press,
    WindowMenu,
    /// The control centre.
    Control,
    Tray,
    /// Pinned windows in the top bar, and the slot a dragged window is offered.
    Pins,
    CommandBar,
    /// A setting changed, or the Settings app's view of one.
    Settings,
    /// Theme, accent, wallpaper, night mode, the looks of apps and terminals.
    Look,
    Voice,
    /// The lock screen and the compositor's password windows.
    Lock,
    /// Agents and the Помощник.
    Agents,
    /// Programs starting, installed or removed.
    Apps,
    /// System sheets: Wi‑Fi, Bluetooth, sound, brightness.
    System,
    Media,
    Game,
    /// Power, sleep, restart and what waits for one.
    Power,
    /// Monitors added, removed or set up.
    Outputs,
    /// The screenshot panel and its picker.
    Shot,
    /// The GPU was reset: everything is drawn anew on a new renderer
    /// ([`crate::backend::gpu_reset`]).
    Gpu,
}

impl Redraw {
    /// The cause as the profile names it.
    pub fn name(self) -> &'static str {
        match self {
            Redraw::Motion => "motion",
            Redraw::Windows => "windows",
            Redraw::Pointer => "pointer",
            Redraw::Keys => "keys",
            Redraw::Dock => "dock",
            Redraw::Popover => "popover",
            Redraw::Toast => "toast",
            Redraw::Hud => "hud",
            Redraw::Press => "press",
            Redraw::WindowMenu => "window menu",
            Redraw::Control => "control",
            Redraw::Tray => "tray",
            Redraw::Pins => "pins",
            Redraw::CommandBar => "command bar",
            Redraw::Settings => "settings",
            Redraw::Look => "look",
            Redraw::Voice => "voice",
            Redraw::Lock => "lock",
            Redraw::Agents => "agents",
            Redraw::Apps => "apps",
            Redraw::System => "system",
            Redraw::Media => "media",
            Redraw::Game => "game",
            Redraw::Power => "power",
            Redraw::Outputs => "outputs",
            Redraw::Shot => "shot",
            Redraw::Gpu => "gpu reset",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_lower_case_and_unique() {
        let all = [
            Redraw::Motion, Redraw::Windows, Redraw::Pointer, Redraw::Keys, Redraw::Dock, Redraw::Popover, Redraw::Toast,
            Redraw::Hud, Redraw::Press, Redraw::WindowMenu, Redraw::Control, Redraw::Tray, Redraw::Pins, Redraw::CommandBar,
            Redraw::Settings, Redraw::Look, Redraw::Voice, Redraw::Lock, Redraw::Agents, Redraw::Apps, Redraw::System,
            Redraw::Media, Redraw::Game, Redraw::Power, Redraw::Outputs, Redraw::Shot, Redraw::Gpu,
        ];
        let names: std::collections::HashSet<_> = all.iter().map(|r| r.name()).collect();
        assert_eq!(names.len(), all.len());
        assert!(names.iter().all(|n| *n == n.to_lowercase()));
    }
}
