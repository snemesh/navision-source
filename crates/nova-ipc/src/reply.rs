// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lines the compositor writes back: replies, pushed events inside them, screenshots.

use crate::{FocusMode, RestartInfo, AppInfo, CommandAnswerInfo, CommandRowInfo, DeskInfo, Event, MediaInfo, Recorded, OutputInfo, ShortcutInfo, SpeechStatus, SystemState, TrayInfo, TrayMenu, VoiceInfo, WindowInfo, WorkspaceInfo};
#[cfg(doc)]
use crate::Request;
use serde::{Deserialize, Serialize};

/// A line from the compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Version { protocol: u32, compositor: String },
    Windows { windows: Vec<WindowInfo> },
    Workspaces { workspaces: Vec<WorkspaceInfo> },
    Outputs { outputs: Vec<OutputInfo> },
    /// The request was carried out.
    Ok,
    /// [`Request::UserDesk`]: the desktop is lent by the dispatcher of
    /// task `task` until `until` (Unix ms) for `why`, not by the user's
    /// click: the tools ask again before each step and go back when it ends.
    UserDeskLent { task: u64, until: i64, why: String },
    Screenshot(Screenshot),
    Shortcuts { shortcuts: Vec<ShortcutInfo> },
    Apps { apps: Vec<String> },
    AppList {
        apps: Vec<AppInfo>,
        /// A removal under way. Missing from older compositors.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        removing: Option<crate::RemovalInfo>,
        /// «Программы» lists hidden programs too ([`crate::Request::ShowHiddenApps`]).
        #[serde(default)]
        show_hidden: bool,
    },
    /// What the user picked to share: a monitor ([`OutputInfo::name`]) or a
    /// window (its identifier in ext-foreign-toplevel-list).
    Picked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
    },
    /// A [`Request::Gesture`] ended: `completed`, or stopped early with
    /// the reason in `interrupted` (`the user took over`); `pointer` is
    /// where the pointer is now, logical pixels of the desktop.
    Gesture {
        completed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interrupted: Option<String>,
        pointer: (f64, f64),
    },
    /// [`Request::WaitSettled`]: whether the screen came to rest, and how
    /// long the compositor waited; unsettled, what the last change was
    /// (a motion, a window that drew), when the compositor tells it.
    Settled {
        settled: bool,
        waited_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changing: Option<String>,
    },
    /// [`Request::WaitWindowReady`]: the focused window's current desktop frame.
    WindowReady { id: u64, frame: crate::Frame },
    /// [`Request::PointerPosition`], logical pixels of the desktop, and the
    /// output it is on.
    PointerPosition {
        x: f64,
        y: f64,
        #[serde(default)]
        output: String,
    },
    /// What [`Request::System`] asked for. Boxed: the state is by far the
    /// largest reply, and every other line would carry its size; the JSON
    /// is the same.
    System {
        state: Box<SystemState>,
        /// «Не беспокоить» and its kind while it is on (the compositor's,
        /// not the system service's): what the control centre's Focus tile shows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus: Option<FocusMode>,
    },
    /// What the command bar shows ([`Request::CommandBar`]): open or not,
    /// its query, its rows and the selected one.
    CommandBar {
        open: bool,
        #[serde(default)]
        text: String,
        #[serde(default)]
        rows: Vec<CommandRowInfo>,
        #[serde(default)]
        selected: usize,
        /// Nova was asked: her answer, which takes the rows' place.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<CommandAnswerInfo>,
    },
    /// [`Request::ShellHits`]: topmost first.
    ShellHits { hits: Vec<ShellHit> },
    /// What [`Request::Tray`] asked for: the programs in the tray, in the
    /// order they came, those not shown (passive) too.
    Tray { items: Vec<TrayInfo> },
    /// The menu of tray icon `id`, now open on screen.
    TrayMenu { id: u64, menu: TrayMenu },
    /// What [`Request::Media`] asked for: the players in the order they
    /// came; `on` is false when Settings → Стол и Док turned the music
    /// off (no player is read then).
    Media {
        players: Vec<MediaInfo>,
        #[serde(default)]
        on: bool,
    },
    /// [`Request::Record`] started: stop it with this id.
    Recording { id: u64 },
    /// [`Request::StopRecording`]: the recording ended, its frames written.
    Recorded(Recorded),
    /// [`Request::AgentDesk`]: how the agent desk is now.
    AgentDesk(DeskInfo),
    /// [`Request::Restart`]: whether a restart is pending and what it waits for.
    Restart(RestartInfo),
    /// [`Request::Profile`]: whether the frame statistics are on, and the
    /// last `frame stats` line logged, if any; the look's level the frames
    /// chose (`full`, `frugal`, `plain`, `still`; none from older builds).
    Profile {
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quality: Option<String>,
    },
    /// [`Request::Speak`]: the speech's id, for appending to it, stopping it
    /// and telling its events apart.
    Speech { utterance: u64 },
    /// [`Request::Voices`]: the voices of the engine in use and the one
    /// chosen (empty: the engine's own for the language).
    Voices {
        engine: String,
        current: String,
        #[serde(default)]
        language: String,
        voices: Vec<VoiceInfo>,
    },
    /// [`Request::SpeechStatus`].
    SpeechStatus(SpeechStatus),
    /// The request was refused or not understood; the connection goes on.
    Error { message: String },
    /// A section of Settings as its window draws it ([`Request::SettingsModel`]).
    SettingsModel { model: Box<crate::SectionModel> },
    /// Pushed after [`Request::Subscribe`], never a reply.
    Event { event: Event },
    /// A reply of a kind this build does not know: a newer compositor. It
    /// still answers its request, so the next reply is not taken for it.
    #[serde(other)]
    Unknown,
}

/// What [`Request::Screenshot`] took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screenshot {
    /// Size of the image in physical pixels (logical × output scale).
    pub width: u32,
    pub height: u32,
    /// Where the PNG was written, when the request gave a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The PNG itself, base64 (standard alphabet, padded), when it gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png: Option<String>,
    /// The part of the desktop the picture shows, logical pixels: a point
    /// of the picture is `area.x + px × area.w ÷ width` on the desktop (the
    /// same for y). Agents click at what they saw without working out the
    /// scale, the window's place or its shadow. `None` from older compositors
    /// and for a window not on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<crate::Frame>,
}

impl Screenshot {
    /// A reply that carries the PNG itself.
    pub fn inline(width: u32, height: u32, png: &[u8]) -> Self {
        use base64::Engine;
        Screenshot { width, height, path: None, png: Some(base64::engine::general_purpose::STANDARD.encode(png)), area: None }
    }

    /// The PNG's bytes, when it came in the reply.
    pub fn png_bytes(&self) -> Option<Result<Vec<u8>, String>> {
        use base64::Engine;
        let png = self.png.as_deref()?;
        Some(base64::engine::general_purpose::STANDARD.decode(png).map_err(|e| format!("screenshot: bad base64: {e}")))
    }
}

/// A place of the chrome that does something when pressed: logical pixels
/// of the desktop, and what it does in the shell's own words
/// (`Settings(Speech(Provider(1)))`, `Settings(Section(9))`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellHit {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub action: String,
    /// What it is to a person, as AT-SPI names roles (`button`, `page tab`,
    /// `menu item`…); empty for places nobody presses on purpose (a resize
    /// band) and for places something else covers. Missing from older
    /// compositors.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    /// What it says or is called, in the user's words (`Bluetooth`,
    /// `Закрыть`). Missing from older compositors.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Whether a switch is on; none for places that are no switch.
    /// Missing from older compositors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::tests::round_trip;
    use crate::{Frame, ModeInfo, Request, ShortcutTable, PROTOCOL};

    fn window() -> WindowInfo {
        WindowInfo {
            id: 3,
            title: "~ — foot\nвторая строка".into(),
            app_id: "foot".into(),
            workspace: 2,
            frame: Frame { x: 12.5, y: 50.0, w: 800.0, h: 600.0 },
            focused: true,
            maximized: false,
            fullscreen: false,
            minimized: true,
            builtin: false,
            output: "HDMI-A-1".into(),
            content: Some(Frame { x: 12.5, y: 94.0, w: 800.0, h: 556.0 }),
            surface: Some(Frame { x: -13.5, y: 71.0, w: 852.0, h: 608.0 }),
            pid: Some(4242),
            over_tiles: true,
            tabs: Vec::new(),
            drawn: true,
        }
    }

    #[test]
    fn a_window_of_an_older_compositor_has_no_content_surface_or_pid() {
        let mut old = serde_json::to_value(window()).unwrap();
        let o = old.as_object_mut().unwrap();
        o.remove("content");
        o.remove("surface");
        o.remove("pid");
        o.remove("drawn");
        let w: WindowInfo = serde_json::from_value(old).unwrap();
        assert_eq!((w.content, w.surface, w.pid), (None, None, None));
        assert!(!w.drawn, "an older compositor's window is not known to have drawn");
        let unknown = WindowInfo { content: None, surface: None, pid: None, ..window() };
        let line = String::from_utf8(crate::to_line(&unknown)).unwrap();
        assert!(!line.contains("content") && !line.contains("surface") && !line.contains("pid"), "unknowns are left out: {line}");
    }

    #[test]
    fn messages_and_events_round_trip() {
        for event in [
            Event::WindowOpened { window: window() },
            Event::WindowClosed { id: 3 },
            Event::WindowFocused { id: Some(3) },
            Event::WindowFocused { id: None },
            Event::WindowTitleChanged { id: 3, title: "vim".into() },
            Event::WindowMoved { id: 3, workspace: 1 },
            Event::WorkspaceSwitched { workspace: 2 },
        ] {
            round_trip(Message::Event { event });
        }
        round_trip(Message::Version { protocol: PROTOCOL, compositor: "0.1.0".into() });
        round_trip(Message::Windows { windows: vec![window()] });
        let steam = nova_system::Package::new(nova_system::Origin::Apt, "steam-installer");
        round_trip(Message::AppList {
            apps: vec![
                crate::AppInfo { name: "Steam".into(), file: "steam.desktop".into(), hidden: false, package: Some(steam), icon: Some("/usr/share/icons/steam.png".into()), app_id: "steam".into() },
                crate::AppInfo { name: "Notes".into(), file: "notes.desktop".into(), hidden: true, package: None, icon: None, app_id: String::new() },
            ],
            removing: Some(crate::RemovalInfo { name: "Steam".into(), percent: Some(40) }),
            show_hidden: true,
        });
        round_trip(Message::Workspaces { workspaces: vec![WorkspaceInfo { workspace: 1, active: true, tiled: false, layout: "grid".into(), masters: 1, ratio: 0.55, windows: vec![3, 1], output: "HDMI-A-1".into(), over_tiles: vec![3] }] });
        round_trip(Message::Outputs {
            outputs: vec![OutputInfo {
                name: "HDMI-A-1".into(),
                width: 1920.0,
                height: 1080.0,
                scale: 2.0,
                refresh_mhz: 60_000,
                work_area: Frame { x: 12.0, y: 50.0, w: 1896.0, h: 934.0 },
                x: 0.0,
                y: 0.0,
                active: true,
                workspace: 1,
                make: "Samsung".into(),
                model: "Odyssey G8".into(),
                serial: "DEMO000001".into(),
                modes: vec![ModeInfo { width: 3840, height: 2160, refresh_mhz: 240_000, preferred: false, current: true }],
                vrr: Some(false),
                vrr_policy: None,
                transform: "normal".into(),
            }],
        });
        round_trip(Message::Ok);
        round_trip(Message::System { state: Box::default(), focus: None });
        round_trip(Message::System { state: Box::default(), focus: Some(FocusMode::DoNotDisturb) });
        round_trip(Message::Tray { items: Vec::new() });
        round_trip(Message::CommandBar { open: true, text: "тер".into(), rows: vec![CommandRowInfo { title: "Терминал".into(), tag: "Приложение".into() }], selected: 0, answer: None });
        round_trip(Message::CommandBar { open: true, text: "Сколько места?".into(), rows: Vec::new(), selected: 0, answer: Some(CommandAnswerInfo { text: "214 ГБ".into(), phase: "done".into(), approval: None, session: Some(9) }) });
        round_trip(Message::TrayMenu { id: 1, menu: TrayMenu::default() });
        round_trip(Message::Media { players: Vec::new(), on: true });
        round_trip(Message::Shortcuts {
            shortcuts: vec![ShortcutInfo {
                action: "desk".into(),
                label: "Рабочий стол 1–3".into(),
                table: ShortcutTable::Pc,
                chords: vec!["Alt+#".into()],
                fixed: false,
                custom: true,
            }],
        });
        round_trip(Message::Error { message: "no window 9".into() });
        round_trip(Message::Speech { utterance: 12 });
        round_trip(Message::Voices {
            engine: "soniox".into(),
            current: "Andrei".into(),
            language: "ru".into(),
            voices: vec![VoiceInfo { id: "Andrei".into(), gender: "male".into(), description: "Russian".into(), languages: vec!["ru".into()] }],
        });
        round_trip(Message::SpeechStatus(SpeechStatus { engine: "soniox".into(), speaking: Some(3), queued: vec![3, 4], running: true, agents: true, ..Default::default() }));
        for event in [
            Event::SpeechStarted { utterance: 3 },
            Event::SpeechEnded { utterance: 3, reason: crate::SpeechEnd::Cut },
            Event::SpeechFailed { utterance: 3, reason: "Нет ключа".into() },
            Event::SpeechHeard { utterance: 3, chars: 42, exact: true },
            Event::Heard { text: "Который час?".into() },
            Event::Hearing { text: "Который".into(), tail: " час".into() },
            Event::Level { level: 0.5 },
            Event::Voice { on: true },
            Event::Near { on: false },
            Event::Listening { state: crate::ListenState::On, echo: Some("cancelled".into()), reason: None },
            Event::SettingsChanged { model: Box::new(nova_settings::DockModel { dock: 1, ..Default::default() }.into()) },
        ] {
            round_trip(Message::Event { event });
        }
        round_trip(Message::SettingsModel { model: Box::new(nova_settings::MouseModel { natural_scroll: true, ..Default::default() }.into()) });
        round_trip(Message::Screenshot(Screenshot { width: 3840, height: 2160, path: Some("/tmp/a.png".into()), png: None, area: None }));
        round_trip(Message::Screenshot(Screenshot { width: 640, height: 360, path: None, png: None, area: Some(crate::Frame { x: 10.0, y: 20.0, w: 1280.0, h: 720.0 }) }));
        round_trip(Message::Screenshot(Screenshot::inline(2, 1, b"\x89PNG")));
    }

    #[test]
    fn a_boxed_system_state_is_the_same_line() {
        let state = SystemState { draw: nova_system::Part::Ready(nova_system::Draw { watts: Some(14) }), batteries: nova_system::Part::Missing, ..Default::default() };
        let line = serde_json::to_value(Message::System { state: Box::new(state.clone()), focus: None }).unwrap();
        let unboxed = serde_json::json!({ "kind": "system", "state": serde_json::to_value(&state).unwrap() });
        assert_eq!(line, unboxed, "the box is not on the wire");
        assert_eq!(line["state"]["draw"], serde_json::json!({ "status": "ready", "value": { "watts": 14 } }));
        let back: Message = serde_json::from_value(unboxed).unwrap();
        assert_eq!(back, Message::System { state: Box::new(state), focus: None });
    }

    #[test]
    fn newer_compositors_stay_readable() {
        let newer: Message = serde_json::from_str(r#"{"kind":"weather","sunny":true}"#).unwrap();
        assert_eq!(newer, Message::Unknown, "a reply of a newer compositor is still a reply");
        let msg: Message = serde_json::from_str(r#"{"kind":"event","event":{"type":"window_shaken","id":3}}"#).unwrap();
        assert_eq!(msg, Message::Event { event: Event::Unknown });
        let msg: Message = serde_json::from_str(r#"{"kind":"event","event":{"type":"window_closed","id":3,"reason":"crash"}}"#).unwrap();
        assert_eq!(msg, Message::Event { event: Event::WindowClosed { id: 3 } });
        let out: OutputInfo = serde_json::from_str(r#"{"name":"HDMI-A-1","width":1920,"height":1080,"scale":2,"refresh_mhz":60000,"work_area":{"x":12,"y":50,"w":1896,"h":934}}"#).unwrap();
        assert_eq!((out.x, out.y, out.active, out.workspace), (0.0, 0.0, false, 0), "one output of an older compositor");
        let req: Request = serde_json::from_str(r#"{"op":"focus","id":3,"animate":false}"#).unwrap();
        assert_eq!(req, Request::Focus { id: 3 });
    }
}
