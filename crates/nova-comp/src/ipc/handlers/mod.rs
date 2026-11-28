// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who answers a control socket request: every subsystem has a handler
//! that names the requests it takes and answers them through a narrow
//! port of its own, never the whole compositor. A new request is a new
//! `takes` line in its subsystem's handler, a new subsystem a new handler
//! in [`registry`] — not a branch in the socket's reader (`super`).
//!
//! The reply is [`Answer::Now`] or [`Answer::Later`]: one that comes later
//! goes out with `NovaState::ipc_reply`, and the client's later requests
//! wait for it. The socket marks the client waiting before the handler
//! runs, so a reply that comes during it (a restart that cannot start) is
//! in order too.

pub(crate) mod agents;
pub(crate) mod apps;
pub(crate) mod capture;
pub(crate) mod desktop;
pub(crate) mod devices;
pub(crate) mod hands;
pub(crate) mod media;
pub(crate) mod outputs;
pub(crate) mod profile;
pub(crate) mod reload;
pub(crate) mod scanout;
pub(crate) mod session;
pub(crate) mod settings;
pub(crate) mod shell;
pub(crate) mod shot;
pub(crate) mod system;
pub(crate) mod tray;
pub(crate) mod typing;
pub(crate) mod voice;

use super::Door;
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// What a handler answers.
#[derive(Debug, PartialEq)]
pub(crate) enum Answer {
    Now(Message),
    /// The reply comes with `NovaState::ipc_reply`.
    Later,
}

impl Answer {
    pub(crate) fn error(message: impl Into<String>) -> Self {
        Self::Now(Message::Error { message: message.into() })
    }

    /// [`Message::Ok`], or the refusal.
    pub(crate) fn done(result: Result<(), String>) -> Self {
        Self::Now(result.map_or_else(|message| Message::Error { message }, |()| Message::Ok))
    }

    /// The reply, or the refusal.
    pub(crate) fn of(result: Result<Message, String>) -> Self {
        Self::Now(result.unwrap_or_else(|message| Message::Error { message }))
    }

    /// The reply now, else later.
    pub(crate) fn now_or_later(reply: Option<Message>) -> Self {
        reply.map_or(Self::Later, Self::Now)
    }

    /// Started, the reply comes later; else the refusal now.
    pub(crate) fn later(started: Result<(), String>) -> Self {
        started.map_or_else(Self::error, |()| Self::Later)
    }
}

/// The client a request came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asker {
    pub id: u64,
    pub door: Door,
}

/// A subsystem's requests: which it takes and how it answers them, seeing
/// only `S` — the port it needs, implemented by the compositor and by a
/// fake in tests.
pub(crate) trait Handler<S: ?Sized> {
    /// In logs and in the test that every request has a handler.
    fn name(&self) -> &'static str;
    fn takes(&self, req: &Request) -> bool;
    /// Answer `req`, which [`Self::takes`] took. Locks and agents' limits
    /// were looked at already (`super::locked`, `super::agent`).
    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer;
}

/// The handlers of every subsystem; each request has exactly one.
pub(crate) struct Registry<S: ?Sized> {
    handlers: Vec<Box<dyn Handler<S>>>,
}

impl<S: ?Sized> Registry<S> {
    pub(crate) fn new() -> Self {
        Self { handlers: Vec::new() }
    }

    pub(crate) fn with(mut self, handler: impl Handler<S> + 'static) -> Self {
        self.handlers.push(Box::new(handler));
        self
    }

    /// The handler that takes `req`.
    pub(crate) fn find(&self, req: &Request) -> Option<&dyn Handler<S>> {
        self.handlers.iter().find(|h| h.takes(req)).map(|h| &**h)
    }

    #[cfg(test)]
    fn takers(&self, req: &Request) -> Vec<&'static str> {
        self.handlers.iter().filter(|h| h.takes(req)).map(|h| h.name()).collect()
    }
}

/// Every subsystem's handler, as the compositor answers them.
pub(crate) fn registry() -> Registry<NovaState> {
    Registry::new()
        .with(desktop::Desktop)
        .with(outputs::Outputs)
        .with(devices::Devices)
        .with(capture::Capture)
        .with(shot::Screenshotter)
        .with(scanout::Scanout)
        .with(apps::Apps)
        .with(voice::Voice)
        .with(hands::Hands)
        .with(system::System)
        .with(tray::Tray)
        .with(media::Media)
        .with(shell::Shell)
        .with(settings::Settings)
        .with(agents::Agents)
        .with(session::Session)
        .with(reload::Reload)
        .with(profile::Profile)
        .with(typing::Typing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::{Bar, DeskAction, Dock, Frame, MediaAct, PickMode, ShotKind, SystemChange, Theme, TrayAct};

    /// One request of every kind there is.
    fn every_request() -> Vec<Request> {
        use Request as R;
        let f = Frame { x: 0.0, y: 0.0, w: 10.0, h: 10.0 };
        let s = String::new;
        vec![
            R::Version,
            R::Windows,
            R::Workspaces,
            R::Outputs,
            R::Focus { id: 1 },
            R::Close { id: 1 },
            R::SetFrame { id: 1, frame: f },
            R::ToggleMaximize { id: 1 },
            R::Minimize { id: 1 },
            R::ToggleFullscreen { id: 1 },
            R::MoveToWorkspace { id: 1, workspace: 1 },
            R::SwitchWorkspace { workspace: 1 },
            R::ToggleTiling,
            R::SetLayout { layout: None, masters: None, ratio: None },
            R::SwapMaster { id: 1 },
            R::MoveToOutput { id: 1, output: s() },
            R::FocusOutput { output: s() },
            R::AddOutput { mode: s() },
            R::RemoveOutput { output: s() },
            R::ConfigureOutput { output: s(), mode: None, scale: None, vrr: None, vrr_policy: None, transform: None },
            R::Pointer { x: 0.0, y: 0.0, click: false, hold: None, right: false },
            R::Keyboard { keys: Vec::new() },
            serde_json::from_str(r#"{"op":"gesture","gesture":{"kind":"click","at":{"x":1,"y":1}}}"#).expect("a gesture"),
            serde_json::from_str(r#"{"op":"wait_settled"}"#).expect("a settle"),
            R::WaitWindowReady { id: 1, timeout_ms: 1500 },
            R::PointerPosition,
            R::ShellHits,
            R::Spawn { command: s() },
            R::SetTheme { theme: Theme::Dark },
            R::SetWallpaper { wallpaper: s() },
            R::SetAccent { accent: s() },
            R::SetDock { dock: Dock::Auto },
            R::SetBar { bar: Bar::Min },
            R::SetGlass { transparency: None, blur: None },
            R::SetAutoLayout { auto: None, double_shift: None },
            R::Ask { question: s(), cwd: None },
            R::AskIn { session: 1, question: s() },
            R::Subscribe,
            serde_json::from_str(r#"{"op":"screenshot"}"#).expect("a screenshot"),
            R::Scanout { output: None, path: s() },
            R::Shortcuts,
            R::TermTyping { session: 1, on: true },
            R::SetShortcut { action: s(), chords: Vec::new(), mac: false },
            R::ResetShortcut { action: None, mac: false },
            R::Apps,
            R::AppList,
            R::HideApp { name: s(), hidden: true },
            R::ShowHiddenApps { on: true },
            R::RemoveApp { name: s() },
            R::Launch { name: s() },
            R::OpenFolder { path: s() },
            R::OpenSettings { section: None },
            R::SettingsModel { section: s(), watch: false },
            R::SettingsAction { action: nova_ipc::SettingsAction::Close },
            R::AppHits { app_id: s(), hits: Vec::new() },
            R::Shot { kind: ShotKind::Screen },
            R::Pick,
            R::CopyImage { path: s(), text: None, file: false },
            R::CopyText { text: s() },
            R::PickShot { mode: PickMode::default(), hint: None, max_size: None },
            R::OpenShot { path: s(), ai_arrows: Vec::new() },
            R::System,
            R::SetSystem { change: SystemChange::ToggleMute },
            R::Tray,
            R::TrayAction { id: 1, action: TrayAct::Activate },
            R::Media,
            R::MediaAction { player: None, action: MediaAct::PlayPause },
            R::SetMusicBar { on: true },
            R::Control { open: None, key: None },
            R::CommandBar { open: None, text: None, key: None },
            R::SetFocus { on: false, mode: None },
            R::SetNight { on: false },
            serde_json::from_str(r#"{"op":"record","path":"/tmp/a"}"#).expect("a recording"),
            R::StopRecording { id: 1 },
            serde_json::from_str(r#"{"op":"speak","text":"a"}"#).expect("speech"),
            R::StopSpeech { utterance: None },
            R::HoldSpeech { utterance: 1, paused: true },
            R::Voices,
            R::SpeechStatus,
            R::SetVoiceInput { engine: s() },
            serde_json::from_str(r#"{"op":"listen","on":false}"#).expect("listening"),
            R::RestartAgents,
            R::Restart { act: nova_ipc::RestartAct::Status },
            R::Lock,
            R::Reload,
            R::Profile { on: None, whole: false },
            R::AgentDesk { action: DeskAction::Status, width: None, height: None },
            R::UserDesk { why: s(), lent: false },
        ]
    }

    fn op(req: &Request) -> String {
        serde_json::to_value(req).expect("a request is JSON")["op"].as_str().expect("tagged by op").to_owned()
    }

    /// Every `op` the protocol has, as serde names them when it meets one it does not know.
    fn every_op() -> Vec<String> {
        let err = serde_json::from_str::<Request>(r#"{"op":"no such op"}"#).expect_err("an unknown op").to_string();
        let (_, list) = err.split_once("expected one of ").expect("serde lists the variants");
        let list = list.rsplit_once(" at line ").map_or(list, |(list, _)| list);
        list.split(", ").map(|v| v.trim_matches(|c: char| c == '`' || !c.is_ascii_graphic()).to_owned()).filter(|v| !v.is_empty()).collect()
    }

    #[test]
    fn the_samples_cover_the_protocol() {
        let mut sampled: Vec<String> = every_request().iter().map(op).collect();
        sampled.sort();
        let mut ops = every_op();
        ops.sort();
        assert!(ops.len() > 60, "the op list was read: {ops:?}");
        assert_eq!(sampled, ops, "one sample of every request");
    }

    #[test]
    fn every_request_has_exactly_one_handler() {
        let registry = registry();
        for req in every_request() {
            assert_eq!(registry.takers(&req).len(), 1, "{} is taken by {:?}", op(&req), registry.takers(&req));
        }
    }

    #[test]
    fn answers_say_now_or_later() {
        assert_eq!(Answer::done(Ok(())), Answer::Now(Message::Ok));
        assert_eq!(Answer::done(Err("no".into())), Answer::error("no"));
        assert_eq!(Answer::later(Ok(())), Answer::Later);
        assert_eq!(Answer::later(Err("no".into())), Answer::error("no"));
        assert_eq!(Answer::now_or_later(None), Answer::Later);
        assert_eq!(Answer::of(Ok(Message::Ok)), Answer::Now(Message::Ok));
    }
}
