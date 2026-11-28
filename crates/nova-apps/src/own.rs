// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own apps that have no place of their own in the dock (they open
//! from somewhere else: «Разметка» from a screenshot's thumbnail, «Диски»
//! from «Программы», «Просмотр» from a picture), so the shell gives them a
//! face and a name of their own.

/// One of NovaOS's own apps without a dock place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnApp {
    /// «Разметка» (`nova-shot`).
    Markup,
    /// The polkit agent's password window (docs/POLKIT.md).
    Polkit,
    /// «Диски» (`nova-disks`).
    Disks,
    /// «Просмотр» (`nova-view`): its .desktop file, which `nova-portals`
    /// writes for opening pictures, names it by the locale and an icon no
    /// theme has (#2135).
    View,
}

impl OwnApp {
    /// Every one of them.
    pub const ALL: [OwnApp; 4] = [OwnApp::Markup, OwnApp::Polkit, OwnApp::Disks, OwnApp::View];

    /// A system dialog (the password window, an agent's ask): one question
    /// to answer, so only × in its frame — it is answered or closed, never
    /// put away or grown.
    pub fn dialog(self) -> bool {
        matches!(self, OwnApp::Polkit)
    }

    /// Its Wayland app id.
    pub fn app_id(self) -> &'static str {
        match self {
            OwnApp::Markup => "nova-shot",
            OwnApp::Polkit => "nova-polkit-agent",
            OwnApp::Disks => "nova-disks",
            OwnApp::View => "nova-view",
        }
    }
}

/// Which of NovaOS's own apps `app_id` is, if any.
pub fn own_app(app_id: &str) -> Option<OwnApp> {
    OwnApp::ALL.into_iter().find(|a| a.app_id() == app_id)
}

/// Whether `app_id` is a system dialog ([`OwnApp::dialog`]).
pub fn is_dialog(app_id: &str) -> bool {
    own_app(app_id).is_some_and(OwnApp::dialog)
}

/// `app_id` is one of them: nothing needs to look for its icon.
pub fn is_own_app(app_id: &str) -> bool {
    own_app(app_id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_apps_are_known_by_their_app_ids() {
        assert_eq!(own_app("nova-shot"), Some(OwnApp::Markup));
        assert_eq!(own_app("nova-disks"), Some(OwnApp::Disks));
        assert_eq!(own_app("nova-polkit-agent"), Some(OwnApp::Polkit));
        assert_eq!(own_app("nova-view"), Some(OwnApp::View), "«Просмотр» (#2135)");
        assert!(own_app("org.telegram.desktop").is_none());
        assert!(OwnApp::ALL.iter().all(|a| is_own_app(a.app_id())));
    }

    #[test]
    fn only_the_password_and_ask_window_is_a_dialog() {
        assert!(is_dialog("nova-polkit-agent"));
        assert!(!is_dialog("nova-disks") && !is_dialog("nova-shot") && !is_dialog("org.telegram.desktop"));
    }
}
