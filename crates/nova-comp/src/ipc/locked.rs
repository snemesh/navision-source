// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the control socket still does while the session is locked: what
//! shows nothing of the desktop and changes nothing on it. Any program of
//! the user may talk to the socket, so while the screen is locked it may
//! not list or move windows, start programs, read or set the clipboard,
//! drive the pointer or open NovaOS's own windows. A screenshot of the
//! screen shows the locker alone ([`crate::render::scene_elements`]) and
//! one of a window is refused there.

use nova_ipc::Request;

/// Said to a client whose request waits for the unlock.
pub const REFUSED: &str = "the session is locked";

/// The headless backend's own test devices (`nova-ctl keyboard`,
/// `nova-ctl pointer`): no person sits at a headless NovaOS, and its lock
/// screen is tested by typing into it (`scripts/check-lock`). Every other
/// backend refuses them anyway.
pub fn test_device(req: &Request) -> bool {
    matches!(req, Request::Keyboard { .. } | Request::Pointer { .. })
}

/// Whether `req` may be answered while the session is locked. Every
/// request is named: a new one is decided here before it builds.
pub fn allowed(req: &Request) -> bool {
    use Request as R;
    match req {
        R::Version | R::Outputs | R::PointerPosition | R::System | R::WaitSettled { .. } => true,
        // The theme and rules read again: the locked screen is the locker's.
        R::Reload => true,
        // How frames are paced tells nothing of what they show.
        R::Profile { .. } => true,
        // Monitors come and go while locked, and each gets the lock.
        R::AddOutput { .. } | R::RemoveOutput { .. } | R::ConfigureOutput { .. } => true,
        R::Screenshot { .. } | R::Scanout { .. } => true,
        // A recording of the screen shows the locker alone, as a screenshot does.
        R::Record { .. } | R::StopRecording { .. } => true,
        // Silence is always allowed; what the voice is tells nothing private.
        R::StopSpeech { .. } | R::SpeechStatus | R::Voices => true,
        // A pause is silence; going on is reading aloud.
        R::HoldSpeech { paused, .. } => *paused,
        // Nothing is read aloud to the room, nor heard, while the user is away.
        R::Speak { .. } | R::Listen { .. } => false,
        R::OpenSettings { .. } | R::SettingsModel { .. } | R::SettingsAction { .. } | R::AppHits { .. } => false,
        // Whether a restart waits tells nothing private; restarting is the user's, at the desktop.
        R::Restart { act } => *act == nova_ipc::RestartAct::Status,
        // Locked already: nothing to do, and nothing is shown.
        R::Lock => true,
        // Terminals go on typing; the lock screen is silent anyway.
        R::TermTyping { .. } => true,
        R::Windows
        | R::ShellHits
        | R::Workspaces
        | R::Focus { .. }
        | R::WaitWindowReady { .. }
        | R::Close { .. }
        | R::SetFrame { .. }
        | R::ToggleMaximize { .. }
        | R::Minimize { .. }
        | R::ToggleFullscreen { .. }
        | R::MoveToWorkspace { .. }
        | R::SwitchWorkspace { .. }
        | R::ToggleTiling
        | R::SetLayout { .. }
        | R::SwapMaster { .. }
        | R::MoveToOutput { .. }
        | R::FocusOutput { .. }
        | R::Pointer { .. }
        | R::Keyboard { .. }
        | R::Gesture { .. }
        | R::Spawn { .. }
        | R::SetTheme { .. }
        | R::SetWallpaper { .. }
        | R::SetAccent { .. }
        | R::SetDock { .. }
        | R::SetBar { .. }
        | R::SetGlass { .. }
        | R::SetAutoLayout { .. }
        | R::Ask { .. }
        | R::AskIn { .. }
        | R::Subscribe
        // The tray tells which programs run, and its menus open on the desktop.
        | R::Tray
        | R::TrayAction { .. }
        // What plays tells what the user does; the media keys still work.
        | R::Media
        | R::MediaAction { .. }
        | R::SetMusicBar { .. }
        | R::SetVoiceInput { .. }
        | R::Shortcuts
        | R::SetShortcut { .. }
        | R::ResetShortcut { .. }
        | R::Apps
        | R::AppList
        | R::HideApp { .. }
        | R::ShowHiddenApps { .. }
        | R::RemoveApp { .. }
        | R::Launch { .. }
        | R::OpenFolder { .. }
       
        | R::Shot { .. }
        | R::Pick
        | R::CopyImage { .. }
        | R::CopyText { .. }
        | R::PickShot { .. }
        | R::OpenShot { .. }
        | R::SetSystem { .. }
        | R::Control { .. } | R::CommandBar { .. }
        | R::SetFocus { .. }
        | R::SetNight { .. }
        | R::AgentDesk { .. }
        | R::UserDesk { .. }
        | R::RestartAgents => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_session_shows_and_changes_nothing_through_the_socket() {
        assert!(allowed(&Request::Version) && allowed(&Request::Outputs));
        for refused in [Request::Windows, Request::Spawn { command: "sh".into() }, Request::Launch { name: "x".into() }, Request::Subscribe, Request::Pick] {
            assert!(!allowed(&refused), "{refused:?}");
        }
        let speak = Request::Speak { text: "секрет".into(), voice: None, priority: Default::default(), utterance: None, more: false, agent: false };
        assert!(!allowed(&speak) && !allowed(&Request::Listen { on: true, mode: Default::default() }));
        assert!(allowed(&Request::Restart { act: nova_ipc::RestartAct::Status }), "only asked");
        assert!(!allowed(&Request::Restart { act: nova_ipc::RestartAct::WhenIdle }) && !allowed(&Request::Restart { act: nova_ipc::RestartAct::Now }));
        assert!(allowed(&Request::StopSpeech { utterance: None }) && allowed(&Request::SpeechStatus));
    }
}
