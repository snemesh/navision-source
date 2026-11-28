// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What agents may ask through their own control socket (the agent folder,
//! `crate::agent::folder`). Agents in their sandbox reach NovaOS only there,
//! and every client of it is an agent's: it may see the screen, manage
//! windows, start programs and work with its hands as `nova-mcp`'s tools
//! do, but not change the lock or anything about safety, act as the
//! user's own devices, listen to the room, or make lasting choices that
//! are the user's. The hands themselves keep off password prompts
//! (`crate::agent::hands`), and the lock refuses more for everyone
//! (`super::locked`).

use nova_ipc::{Request, SettingKey, SettingsAction, SystemChange};
use nova_settings::BluetoothAction;
use nova_system::BluetoothSet;

/// The file or folder `req` has the compositor read or write as the user,
/// outside the agent's cage: checked against the cage's rules
/// (`nova_cage::guarded`), so an agent cannot reach a secret or a startup
/// file through it either.
pub fn path_of(req: &Request) -> Option<&str> {
    match req {
        Request::Screenshot { path, .. } => path.as_deref(),
        Request::Record { path, .. } | Request::Scanout { path, .. } | Request::CopyImage { path, .. } | Request::OpenShot { path, .. } | Request::OpenFolder { path } => Some(path),
        _ => None,
    }
}

/// Why an agent may not have the compositor touch `req`'s path in `home`.
pub fn path_refusal(req: &Request, home: &std::path::Path) -> Option<String> {
    let path = std::path::Path::new(path_of(req)?);
    nova_cage::guarded(home, path).map(|rule| format!("{} is out of agents' reach (~/{rule})", path.display()))
}

/// Said before the reason to an agent whose request is refused.
pub const REFUSED: &str = "agents may not do this";

/// Why an agent may not ask `req`, or `None` when it may. Every request is
/// named: a new one is decided here before it builds.
pub fn refusal(req: &Request) -> Option<&'static str> {
    use Request as R;
    match req {
        // Seeing: what the screen and the system show.
        R::Version | R::Windows | R::Workspaces | R::Outputs | R::ShellHits | R::Shortcuts | R::Subscribe => None,
        R::Screenshot { .. } | R::Scanout { .. } | R::Record { .. } | R::StopRecording { .. } => None,
        R::System | R::Tray | R::Media | R::Apps | R::AppList | R::Voices | R::SpeechStatus => None,
        // Windows and desktops, as the user moves them.
        R::Focus { .. }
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
        | R::FocusOutput { .. } => None,
        // The hands: refused while locked or near a password (`crate::agent::hands`).
        R::Gesture { .. } | R::WaitSettled { .. } | R::WaitWindowReady { .. } | R::PointerPosition => None,
        R::Pointer { .. } | R::Keyboard { .. } => Some("a virtual device passes for the user's own hands (no halo, no taking over, the dictation key): agents use gestures"),
        // Virtual monitors of the headless backend; others refuse them anyway.
        R::AddOutput { .. } | R::RemoveOutput { .. } => None,
        R::ConfigureOutput { .. } => Some("a wrong mode can leave the user without a picture: monitors are set in Settings"),
        // Programs, folders and the agent's own desk.
        R::Spawn { .. } | R::Launch { .. } | R::OpenFolder { .. } | R::HideApp { .. } | R::ShowHiddenApps { .. } | R::AgentDesk { .. } => None,
        // The user's own desktop instead of the testing one: asked of everyone ([`asked_of_all`]).
        R::UserDesk { .. } => None,
        R::RemoveApp { .. } => Some("removing a program cannot be undone, and a user's flatpak goes without a password: the user removes programs"),
        // Screenshots the way the user takes them, the clipboard, «Разметка».
        R::Shot { .. } | R::PickShot { .. } | R::CopyImage { .. } | R::CopyText { .. } | R::OpenShot { .. } => None,
        R::Pick => Some("what the user picks there is shared with the screen-sharing portal's caller: not an agent's question"),
        // The look, as Settings shows it: seen at once and undone the same way.
        R::SetTheme { .. }
        | R::SetWallpaper { .. }
        | R::SetAccent { .. }
        | R::SetDock { .. }
        | R::SetBar { .. }
        | R::SetGlass { .. }
        | R::SetAutoLayout { .. }
        | R::SetMusicBar { .. }
        | R::SetVoiceInput { .. }
        | R::SetNight { .. }
        | R::OpenSettings { .. } => None,
        // What Settings show, a key being typed as stars.
        R::SettingsModel { .. } => None,
        R::AppHits { .. } => Some("only NovaOS's own apps tell where their controls are"),
        R::SettingsAction { action } => settings(action),
        // The user's call, but harmless once they agree: asked ([`asked`]).
        R::SetShortcut { .. } | R::ResetShortcut { .. } => None,
        R::SetFocus { .. } => None,
        R::SetSystem { change } => system(change),
        R::TrayAction { .. } | R::MediaAction { .. } => None,
        R::Control { .. } => Some("the control centre's keys reach its Wi‑Fi and Bluetooth switches: agents use set_system"),
        R::CommandBar { .. } => Some("the command bar starts what it finds and asks Nova as the user"),
        // The voice: agents speak as agents, so the setting that silences them applies.
        R::Speak { agent, .. } => (!agent).then_some("agents speak with \"agent\": true, so Settings → Голос can silence them"),
        R::StopSpeech { .. } | R::HoldSpeech { .. } => None,
        R::Listen { .. } => Some("what the user says in the room is not for an agent's ears"),
        R::Ask { .. } | R::AskIn { .. } => Some("a chat the user did not start: agents start theirs through nova-agentd, where approvals apply"),
        // NovaOS itself: agents own the machine; their sessions in nova-agentd survive it.
        R::Restart { .. } => None,
        // Locking hides the desktop; only the user's password opens it, and agents cannot type there.
        R::Lock => None,
        // The theme and rules as their files say: nothing else changes.
        R::Reload => None,
        // Frame statistics: a log line every 5 s while frames are drawn.
        R::Profile { .. } => None,
        // A terminal of the agent's own types: a sound, nothing more.
        R::TermTyping { .. } => None,
        R::RestartAgents => Some("restarting nova-agentd ends every agent's session: the user restarts it from the top bar"),
    }
}

/// Why `req` is the user's to allow, when it is: an agent's request for it
/// waits for the user's yes or no (`crate::agent::ask`), and is refused
/// with this reason when no one can be asked.
pub fn asked(req: &Request) -> Option<&'static str> {
    use Request as R;
    match req {
        R::SetShortcut { .. } | R::ResetShortcut { .. } => Some("shortcuts are the user's hands: a rebind could take away the lock key or make a key start something else"),
        R::SetFocus { on: true, .. } => Some("«Не беспокоить» hides notifications from the user, which is the user's call"),
        R::SetSystem { change: SystemChange::Wifi(false) } => Some("Wi‑Fi off cuts the machine off the network, the agent's own way to the user too"),
        R::UserDesk { .. } => Some(USER_DESK),
        _ => None,
    }
}

/// Why the user's own desktop is the user's to lend.
const USER_DESK: &str = "the user's own desktop is theirs to lend: an agent works and checks on its testing desktop (desk_open)";

/// Whether `req` is asked whichever door it came through. Only agents ask
/// for the user's desktop, and with «Полный доступ» their tools come
/// through the user's own door: that an agent decided so by itself is
/// what the question is for (a live check typed into the user's windows,
/// 2026-11-14).
pub fn asked_of_all(req: &Request) -> bool {
    matches!(req, Request::UserDesk { .. })
}

/// Why an agent may not make `change` of the system, if it may not: what
/// cuts the machine off, trusts a device or network, or removes software.
fn system(change: &SystemChange) -> Option<&'static str> {
    use SystemChange as C;
    match change {
        C::Wifi(true) | C::Bluetooth(true) | C::WifiScan(_) | C::Discover(_) | C::DismissJoin => None,
        C::Volume(_) | C::Muted(_) | C::VolumeStep(_) | C::ToggleMute | C::Output(_) | C::Brightness(_) | C::Profile(_) | C::Media(_) | C::Metering(_) => None,
        // The microphone programs record from, as the control centre chooses it.
        C::Input(_) => None,
        // A program's own volume, as the user's mixer moves it.
        C::StreamVolume { .. } | C::StreamMuted { .. } => None,
        C::Device { connect: true, .. } => None,
        // A headset's noise control and switches: how it sounds, as the volume.
        C::Headset { .. } => None,
        // The computer's name and visibility (a device pairing from there
        // is asked of the user), a device connecting by itself, the search over.
        C::BluetoothSet(BluetoothSet::Name(_) | BluetoothSet::Visible(_) | BluetoothSet::Rescan | BluetoothSet::AutoConnect { on: true, .. }) => None,
        C::BluetoothSet(BluetoothSet::AutoConnect { on: false, .. }) => {
            Some("a keyboard that does not connect by itself leaves the user without it after a restart")
        }
        C::BluetoothSet(BluetoothSet::Reset) => Some("a reset takes the user's Bluetooth keyboard and mouse away for a while"),
        // Asked ([`asked`]).
        C::Wifi(false) => None,
        C::ForgetNetwork { .. } => Some("forgetting a network drops its password, which only the user can give again"),
        C::Bluetooth(false) | C::Device { connect: false, .. } => Some("Bluetooth off can take away the user's keyboard and mouse"),
        C::Join { .. } => Some("which network the machine trusts is the user's call"),
        C::Pair { .. } | C::Confirm(_) | C::Forget { .. } => Some("pairing trusts a device with keys (a keyboard types as the user): the user pairs"),
        C::Remove(_) => Some("removing software is the user's: agents use sudo, which asks the user"),
    }
}

/// Why an agent may not use this control of Settings, if it may not: the
/// look, the pointer, the keyboard's layouts, the terminal, sounds and
/// screenshots are as the typed requests; the microphone, agents' own
/// voice and notices, monitors, accounts, the network and the window's
/// text fields are the user's.
fn settings(action: &SettingsAction) -> Option<&'static str> {
    use nova_settings::MonitorAction as M;
    use SettingKey as K;
    use SettingsAction as A;
    match action {
        A::Open | A::OpenAt(_) | A::Close | A::Section(_) | A::Set(..) | A::Let(_) => None,
        // An app's window zoom: how large it looks, nothing more.
        A::Zoom(..) => None,
        // How the Помощник's chats read: the look, as the typed requests.
        A::AssistantLook(_) => None,
        // A report is read and saved on the machine; the issue form opens in
        // the browser for the user to read and publish (or not) themselves.
        A::Report(_) => None,
        // Фокус off as set_system turns it off; on is asked there ([`asked`]).
        A::Focus(nova_settings::FocusAction::Mode(None)) => None,
        A::Focus(_) => Some("agents turn Фокус on with set_system, which asks the user"),
        A::Toggle(K::VoiceEnabled | K::VoiceHandsFree) => Some("the microphone and dictation are the user's: an agent does not open the room's ears"),
        A::Toggle(K::AgentsSpeak | K::AgentNotices) => Some("how agents are heard and seen is the user's way to quiet them"),
        A::Toggle(K::Vrr | K::VrrAlways) => Some("a wrong refresh can leave the user without a picture: monitors are set in Settings"),
        A::Toggle(K::ClaudeSharedSessions) => Some("which Code sessions Claude Desktop shows on each desktop is the user's"),
        A::Toggle(
            K::Solid | K::Motion | K::Dust | K::Autotile | K::MacLayout | K::IsoSwap | K::NaturalScroll | K::AutoLayout | K::DoubleShift
            | K::ShotCopy | K::ShotThumbnail | K::ShotEditor | K::ShotCursor | K::RecCursor | K::RecFrames | K::AppLook | K::TermBlink
            | K::TermTyping | K::MusicBar | K::DockMagnify | K::PointerAcceleration | K::TapToClick | K::TwoFingerClick
            | K::TypingRestsTrackpad | K::Sounds | K::SoundsHover | K::SoundsTyping | K::SoundsTypingOut,
        ) => None,
        // How key presses count, as the rest of Клавиатура: the switch is
        // the user's and the agent's alike, and five Shifts or the page
        // take it back.
        A::Toggle(K::StickyKeys | K::StickyShift5 | K::StickyLock | K::StickyShow | K::StickySound | K::SlowKeys | K::SlowSound | K::BounceKeys) => None,
        // Asked through set_system ([`asked`]), not through the page.
        A::System(SystemChange::Wifi(false)) => Some("agents turn Wi‑Fi off with set_system, which asks the user"),
        A::System(change) => system(change),
        // Which page of Bluetooth shows and how its list looks; pairing by
        // address is pairing, the name goes through set_system.
        A::Bluetooth(BluetoothAction::PairAddress) => Some("pairing trusts a device with keys (a keyboard types as the user): the user pairs"),
        A::Bluetooth(BluetoothAction::SaveName) => Some("agents name the computer with set_system (bluetooth_name)"),
        A::Bluetooth(_) => None,
        A::Appearance(_) | A::Wallpaper(_) | A::Dock(_) | A::Keyboard(_) | A::Terminal(_) | A::Sounds(_) | A::Screenshots(_) => None,
        A::Key(_) => Some("a key typed into Settings' fields passes for the user's hands (keys, passwords): agents use the typed requests"),
        A::Wifi(_) | A::JoinNetwork(_) | A::JoinHidden => Some("which network the machine trusts is the user's call"),
        // Which monitor the page shows, its menus, the night mode (as set_system has it) and going
        // back from a mode on trial leave the picture as it was.
        A::Monitors(M::Monitor(_) | M::Menu(_) | M::CloseMenu | M::Night(_) | M::Revert) => None,
        A::Monitors(M::Resolution(_) | M::Refresh(_) | M::Scale(_) | M::Keep | M::Flip) => {
            Some("a wrong mode can leave the user without a picture: monitors are set in Settings")
        }
        A::Assistant(_) | A::Roles(_) | A::Context(_) | A::Voice(_) | A::Speech(_) => Some("the assistant's and the voice's settings hold keys and decide what agents may do: the user sets them"),
        A::Dispatcher(_) => Some("dispatcher forms belong to the Settings app; use dispatcher_settings on agentd for saved data"),
        // Pairing a phone gives it the user's projects; access listens on the network: the user's, in Settings → Телефон.
        A::Phone(_) => Some("phone access and pairing are the user's: they grant a phone the user's projects"),
        A::Accounts(_) | A::Agents(_) => Some("accounts sign the user in to services: the user does it"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_into_secrets_or_startup_files_are_refused() {
        let home = std::path::Path::new("/home/u");
        let open = |p: &str| Request::OpenFolder { path: p.into() };
        assert!(path_refusal(&open("/home/u/.ssh"), home).is_some_and(|w| w.contains(".ssh")));
        assert!(path_refusal(&Request::CopyImage { path: "/home/u/.config/autostart/x.png".into(), text: None, file: false }, home).is_some());
        assert_eq!(path_refusal(&open("/home/u/Pictures"), home), None);
        assert_eq!(path_refusal(&Request::Windows, home), None, "no path, nothing to check");
    }
    use nova_ipc::{DeskAction, Theme};

    fn allowed(req: &Request) -> bool {
        refusal(req).is_none() && asked(req).is_none()
    }

    #[test]
    fn agents_see_manage_windows_and_use_their_hands() {
        for req in [
            Request::Version,
            Request::Windows,
            Request::Outputs,
            Request::Subscribe,
            Request::PointerPosition,
            Request::Focus { id: 1 },
            Request::Close { id: 1 },
            Request::Spawn { command: "foot".into() },
            Request::Launch { name: "Files".into() },
            Request::OpenFolder { path: "/tmp".into() },
            Request::AgentDesk { action: DeskAction::Open, width: None, height: None },
            Request::SetTheme { theme: Theme::Dark },
            Request::CopyText { text: "read".into() },
            Request::System,
            Request::SetSystem { change: SystemChange::Volume(40) },
            Request::SetSystem { change: SystemChange::Wifi(true) },
            Request::Restart { act: nova_ipc::RestartAct::WhenIdle },
            Request::Restart { act: nova_ipc::RestartAct::Now },
        ] {
            assert!(allowed(&req), "{req:?}");
        }
        let gesture: Request = serde_json::from_str(r#"{"op":"gesture","gesture":{"kind":"click","at":{"x":4,"y":2}}}"#).unwrap();
        assert!(allowed(&gesture));
    }

    #[test]
    fn agents_change_nothing_about_safety_or_the_users_hands() {
        for req in [
            Request::RestartAgents,
            Request::Pick,
            Request::RemoveApp { name: "x".into() },
            Request::Listen { on: true, mode: Default::default() },
            Request::Control { open: Some(true), key: None },
            Request::SetSystem { change: SystemChange::Bluetooth(false) },
            Request::SetSystem { change: SystemChange::ForgetNetwork { ssid: "home".into() } },
            Request::SetSystem { change: SystemChange::Pair { address: "00:11".into() } },
            Request::SetSystem { change: SystemChange::BluetoothSet(BluetoothSet::Reset) },
            Request::SetSystem { change: SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: "00:11".into(), on: false }) },
            Request::SetSystem { change: SystemChange::Join { ssid: "free".into(), password: None, hidden: false } },
        ] {
            let why = refusal(&req);
            assert!(why.is_some_and(|w| !w.is_empty()), "{req:?}");
        }
        for req in [
            Request::SetShortcut { action: "lock".into(), chords: vec![], mac: false },
            Request::ResetShortcut { action: None, mac: false },
            Request::SetFocus { on: true, mode: None },
            Request::SetSystem { change: SystemChange::Wifi(false) },
        ] {
            assert!(refusal(&req).is_none() && asked(&req).is_some_and(|w| !w.is_empty()), "the user is asked: {req:?}");
            assert!(crate::agent::ask::words(&req, |_, _| None).is_some(), "and told what in words: {req:?}");
        }
        let lend = Request::UserDesk { why: "закрыть окно, о котором сказал пользователь".into(), lent: false };
        assert!(refusal(&lend).is_none() && asked(&lend).is_some() && asked_of_all(&lend), "the user lends their desktop, whichever door asks");
        assert!(crate::agent::ask::words(&lend, |_, _| None).is_some_and(|w| w.detail.contains("закрыть окно")), "and reads why");
        assert!(!asked_of_all(&Request::SetFocus { on: true, mode: None }), "the user's own programs are not asked about the rest");
        assert!(allowed(&Request::SetFocus { on: false, mode: None }), "turning «Не беспокоить» off hides nothing");
        let keyboard: Request = serde_json::from_str(r#"{"op":"keyboard","keys":[]}"#).unwrap();
        let pointer: Request = serde_json::from_str(r#"{"op":"pointer","x":1,"y":2}"#).unwrap();
        assert!(!allowed(&keyboard) && !allowed(&pointer), "virtual devices are the user's");
    }

    #[test]
    fn agents_use_settings_controls_but_not_the_users_own() {
        use nova_ipc::SliderKey;
        let act = |action| Request::SettingsAction { action };
        for action in [
            SettingsAction::Toggle(SettingKey::NaturalScroll),
            SettingsAction::Set(SliderKey::PointerSpeed, 0.3),
            SettingsAction::Let(SliderKey::PointerSpeed),
            nova_settings::KeyboardAction::Layout(1).into(),
            nova_settings::AppearanceAction::DeskLook(1).into(),
            nova_settings::MonitorAction::Monitor(1).into(),
            nova_settings::MonitorAction::Menu(nova_settings::MonitorMenu::Size).into(),
            nova_settings::MonitorAction::Night(true).into(),
            nova_settings::MonitorAction::Revert.into(),
        ] {
            assert!(allowed(&act(action.clone())), "{action:?}");
        }
        for action in [
            SettingsAction::Toggle(SettingKey::VoiceEnabled),
            SettingsAction::Toggle(SettingKey::AgentsSpeak),
            SettingsAction::Toggle(SettingKey::Vrr),
            nova_settings::MonitorAction::Resolution(0).into(),
            nova_settings::MonitorAction::Scale(0).into(),
            nova_settings::MonitorAction::Keep.into(),
            SettingsAction::JoinHidden,
            SettingsAction::System(SystemChange::Wifi(false)),
        ] {
            assert!(!allowed(&act(action.clone())), "{action:?}");
        }
    }

    #[test]
    fn agents_speak_only_as_agents() {
        let speak = |agent| Request::Speak { text: "готово".into(), voice: None, priority: Default::default(), utterance: None, more: false, agent };
        assert!(allowed(&speak(true)));
        assert!(!allowed(&speak(false)), "the setting that silences agents must apply");
        assert!(allowed(&Request::StopSpeech { utterance: None }));
    }

    /// Bluetooth's new controls: the look of the list, the name, being
    /// visible, auto-connect on are the agent's; pairing by address is not.
    #[test]
    fn bluetooth_pages_and_names_are_the_agents_but_pairing_by_address_is_not() {
        use nova_settings::BluetoothPage;
        let auto = BluetoothSet::AutoConnect { address: "AA".into(), on: true };
        for change in [BluetoothSet::Name("Студия".into()), BluetoothSet::Visible(true), BluetoothSet::Rescan, auto] {
            assert_eq!(system(&SystemChange::BluetoothSet(change.clone())), None, "{change:?}");
        }
        for a in [BluetoothAction::Open(BluetoothPage::More), BluetoothAction::NearFirst(false), BluetoothAction::Unnamed(nova_settings::Unnamed::All)] {
            assert_eq!(settings(&SettingsAction::Bluetooth(a.clone())), None, "{a:?}");
        }
        assert!(settings(&SettingsAction::Bluetooth(BluetoothAction::PairAddress)).is_some());
    }
}
