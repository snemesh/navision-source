// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разговор» in the window: what its buttons do, its shortcut (⌘⇧R, taken
//! before anything else has the keys, so a page or a menu shown never
//! swallows it), and the pulse — the microphone's level eased from frame
//! to frame while it listens; the window animates only while it moves.

use super::BrainWindow;
use crate::ui::TalkAction;
use nova_app::KeyEvent;
use std::time::Instant;

/// How quickly the pulse follows the level (seconds to come ~63 % of the way).
const EASE: f32 = 0.09;

/// The microphone's level as drawn.
#[derive(Debug, Default)]
pub(super) struct Pulse {
    shown: f32,
    at: Option<Instant>,
}

impl Pulse {
    /// The level to draw at `now`, eased toward `target`.
    pub(super) fn frame(&mut self, target: f32, now: Instant) -> f32 {
        let dt = nova_anim::clock::since(self.at, now).min(1.0);
        self.at = Some(now);
        self.shown += (target - self.shown) * (1.0 - (-dt / EASE).exp());
        if (target - self.shown).abs() < 0.01 {
            self.shown = target;
        }
        self.shown
    }

    /// Frames still change it.
    pub(super) fn moving(&self, target: f32) -> bool {
        (target - self.shown).abs() >= 0.01
    }
}

/// Whether `k` is ⌘⇧R (Ctrl+Shift+R; Super with a PC keyboard), in any layout.
pub(super) fn is_talk_key(k: &KeyEvent) -> bool {
    match nova_app::edit_key(k) {
        Some((nova_edit::Key::Char(c), mods)) => mods.cmd && mods.shift && !mods.alt && nova_edit::latin(c) == 'r',
        _ => false,
    }
}

impl BrainWindow {
    /// A page («Профили») is shown instead of the chat.
    pub(super) fn pages_open(&self) -> bool {
        self.app.profiles.open || self.app.projects.open
    }

    /// What the microphone's level is now, for the pulse: 0 unless listening.
    pub(super) fn level(&self) -> f32 {
        if self.app.talk.state.listening() { self.app.talk.state.level } else { 0.0 }
    }

    /// What `action` does.
    pub(super) fn talk_act(&mut self, action: TalkAction) {
        let app = &mut self.app;
        match action {
            TalkAction::Toggle => app.toggle_talk(),
            TalkAction::Settings => app.open_voice_settings(),
            TalkAction::HintSeen => app.talk_hint_seen(),
            TalkAction::Dismiss => app.talk.state.status = None,
            TalkAction::Switch => app.switch_talk(),
            TalkAction::MicOn => app.talk_mic_on(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{BrainAction, TalkAction};
    use crate::window::{BrainWindow, Launch};
    use nova_app::{prints::Frames, App, Button, Cx, Event, Look, Measure, Mode, Prim};
    use nova_paint::TextStyle;
    use std::path::PathBuf;
    use std::time::Duration;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// The window over no service, on its frames' waker, at rest ([`Frames::quiet`]).
    fn window(name: &str) -> (BrainWindow, Frames) {
        let settings = std::env::temp_dir().join(format!("nova-brain-talk-win-{name}-{}.json", std::process::id()));
        std::fs::write(&settings, "{}").unwrap();
        let mut f = Frames::new((1040.0, 640.0), None).counted();
        let mut w = BrainWindow::new(PathBuf::from("/nonexistent/nova-brain-talk-win.sock"), settings, f.waker(), &Launch::default());
        let prefs = std::env::temp_dir().join(format!("nova-brain-talk-win-{name}-{}/talk.json", std::process::id()));
        // No compositor in tests: the voice goes nowhere.
        w.app.set_voice(Box::new(Silent), nova_brain::talk::prefs::Prefs { hint_seen: true }, prefs);
        // Not the machine's facts for the empty chat's hints.
        w.app.hints = nova_brain::hints::Hints::with_probe(std::sync::Arc::new(crate::window::tests::Calm));
        // The dispatcher is known: talk asks no service for it. There is no
        // service here, and its «not made» would end talk at a time of its own.
        w.app.sessions = vec![nova_brain::SessionInfo { goal: None, talk: false,
            remote: None,
            account: None, id: 12, provider: nova_agent::Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: nova_agent::Autonomy::Ask,
            effort: None, profile: None, title: "Диспетчер".into(), state: nova_agent::wire::State::Idle, agent_session: None, created: 0, updated: 0,
            plan: None, role: nova_agent::wire::Role::Dispatcher, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(),
            queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }];
        f.quiet(&mut w);
        (w, f)
    }

    fn draw(w: &mut BrainWindow, f: &Frames) -> Vec<Prim> {
        let look = Look { size: (1040.0, 640.0), theme: f.theme(), mode: Mode::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    fn click(w: &mut BrainWindow, action: &BrainAction) {
        let h = w.hits.iter().find(|h| h.action == *action).unwrap_or_else(|| panic!("{action:?} is drawn"));
        let pos = (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos, button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut cx, Event::Release { pos, button: Button::Left, mods: Default::default() });
    }

    /// ⌘⇧R as the compositor sends it: Ctrl+Shift with the letter's keysym
    /// in the layout set (`R`, or `К` on a Russian layout); Super on a PC keyboard.
    fn cmd_shift_r(w: &mut BrainWindow, c: char, logo: bool) {
        let mods = nova_app::Mods { ctrl: !logo, logo, shift: true, alt: false };
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Char(c), mods, text: None, repeat: false }));
    }

    #[test]
    fn the_button_and_cmd_shift_r_turn_talk_on_and_off_whatever_is_shown() {
        let (mut w, f) = window("toggle");
        draw(&mut w, &f);
        click(&mut w, &BrainAction::Talk(TalkAction::Toggle));
        assert!(w.app.talk.state.on());
        let prims = draw(&mut w, &f);
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Завершить")), "the button turns it off");
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Включаю микрофон…")), "the composer says where talk is");
        cmd_shift_r(&mut w, 'R', false);
        assert!(!w.app.talk.state.on(), "⌘⇧R turns it off");
        cmd_shift_r(&mut w, 'К', true);
        assert!(w.app.talk.state.on(), "Super+Shift+К on a Russian layout");
        // A page shown used to take every key: ⌘⇧R must still reach talk.
        w.app.open_profiles();
        cmd_shift_r(&mut w, 'R', false);
        assert!(!w.app.talk.state.on(), "with «Профили» open");
        assert!(w.app.profiles.open, "the page stays");
        // The header's menu open, the transcript clicked: the same.
        w.app.profiles.hide();
        w.app.menu.open = true;
        cmd_shift_r(&mut w, 'r', false);
        assert!(w.app.talk.state.on(), "with the model menu open");
    }

    #[test]
    fn a_paused_microphone_is_crossed_out_and_a_click_brings_it_back() {
        use nova_brain::talk::{Heard, ListenState};
        let (mut w, theme) = window("mic");
        draw(&mut w, &theme);
        click(&mut w, &BrainAction::Talk(TalkAction::Toggle));
        let now = Instant::now();
        w.app.talk.state.heard(&Heard::Listening { state: ListenState::On, echo: None, reason: None }, false, now);
        w.app.talk.state.heard(&Heard::Phrase("Выключи микрофон.".into()), false, now);
        assert!(w.app.talk.state.mic_paused());
        let prims = draw(&mut w, &theme);
        let text = |prims: &[Prim], t: &str| prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == t));
        assert!(text(&prims, "Включить") && !text(&prims, "Завершить"), "the button brings the microphone back");
        assert!(text(&prims, "Микрофон на паузе"), "the composer says so");
        assert!(prims.iter().any(|p| matches!(p, Prim::Icon { icon: nova_paint::Icon::MicOff, .. })), "crossed out");
        click(&mut w, &BrainAction::Talk(TalkAction::MicOn));
        assert!(w.app.talk.state.on() && !w.app.talk.state.mic_paused(), "listening again, talk still on");
        let prims = draw(&mut w, &theme);
        assert!(text(&prims, "Завершить") && !text(&prims, "Включить"));
    }

    #[test]
    fn while_talking_the_field_still_takes_typing_pastes_and_dropped_files() {
        let (mut w, f) = window("field");
        draw(&mut w, &f);
        click(&mut w, &BrainAction::Talk(TalkAction::Toggle));
        assert!(w.app.talk.state.on());
        let prims = draw(&mut w, &f);
        let caret = prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.contains("caret") => Some(rect.x),
            _ => None,
        });
        let line = prims.iter().find_map(|p| match p {
            Prim::Text { pos, text, .. } if text == "Включаю микрофон…" => Some(pos.0),
            _ => None,
        });
        let (caret, line) = (caret.expect("the caret shows: the field is the user's"), line.expect("talk's line in the empty field"));
        assert!(caret < line, "the caret before talk's line: {caret} {line}");
        // A click in the field, a word typed, a paste: all in the draft.
        click(&mut w, &BrainAction::Composer);
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key: nova_app::Key::Char('и'), mods: Default::default(), text: Some("и".into()), repeat: false }));
        w.event(&mut Cx::default(), Event::Paste(" скрин".into()));
        assert_eq!(w.app.composer.draft.text(), "и скрин");
        // A screenshot dropped on the window, files pasted: attached.
        assert!(w.accepts_drop(nova_app::PasteKind::Files) && w.accepts_drop(nova_app::PasteKind::Image));
        w.dropped(&mut Cx::default(), (500.0, 500.0), nova_app::Pasted::Files { paths: vec!["/tmp/скрин.png".into()], cut: false });
        assert_eq!(w.app.composer.attachments.list().len(), 1, "the drop is attached while talking");
        assert!(w.app.talk.state.on(), "and talk goes on");
    }

    /// The desktop's dispatcher (12) and project «p-nova»'s (30).
    fn two_dispatchers(w: &mut BrainWindow) {
        use nova_agent::wire::{Role, SessionInfo};
        let session = |id: u64, project: Option<&str>| {
            let mut s: SessionInfo = serde_json::from_str(r#"{"id":0,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
            (s.id, s.role, s.project, s.title) = (id, Role::Dispatcher, project.map(String::from), "Диспетчер".into());
            s
        };
        w.app.sessions = vec![session(12, None), session(30, Some("p-nova"))];
    }

    /// The status line says whom the voice talks with: in a project's
    /// dispatcher, that dispatcher; switched, the desktop's.
    #[test]
    fn in_a_projects_dispatcher_the_line_names_it_and_switches_to_the_desktops() {
        let (mut w, theme) = window("project");
        two_dispatchers(&mut w);
        w.app.select(30);
        draw(&mut w, &theme);
        click(&mut w, &BrainAction::Talk(TalkAction::Toggle));
        let text = |prims: &[Prim], t: &str| prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == t));
        let prims = draw(&mut w, &theme);
        assert!(text(&prims, "Голос: Диспетчер p-nova"), "the project's dispatcher, by its project");
        click(&mut w, &BrainAction::Talk(TalkAction::Switch));
        let prims = draw(&mut w, &theme);
        assert!(text(&prims, "Голос: Диспетчер рабочего стола"), "switched to the desktop's");
        assert_eq!(w.app.current, Some(30), "the window stays");
    }

    /// Seen live 2026-11-11: talking with the desktop's dispatcher, a click
    /// on NovaOS's project dispatcher in the sidebar threw the window back
    /// to the desktop's. It stays, and the voice goes with it.
    #[test]
    fn a_click_on_a_projects_dispatcher_while_talking_stays_and_takes_the_voice() {
        let (mut w, theme) = window("project-click");
        // The voice talks with the dispatcher itself, as with a service that makes no secretary (`nova_brain::talk`).
        w.app.talk.found.no_secretaries = true;
        two_dispatchers(&mut w);
        w.app.select(12);
        draw(&mut w, &theme);
        click(&mut w, &BrainAction::Talk(TalkAction::Toggle));
        draw(&mut w, &theme);
        click(&mut w, &BrainAction::Select(30));
        let prims = draw(&mut w, &theme);
        assert_eq!(w.app.current, Some(30), "the project's dispatcher stays shown");
        assert_eq!(w.app.talk.follow.id, Some(30), "the voice talks with it");
        assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "Голос: Диспетчер p-nova")), "and says so");
    }

    #[test]
    fn the_pulse_eases_toward_the_level_and_rests() {
        let mut p = Pulse::default();
        let t0 = Instant::now();
        assert_eq!(p.frame(0.8, t0), 0.0, "the first frame starts from rest");
        assert!(p.moving(0.8));
        let v = p.frame(0.8, t0 + Duration::from_millis(45));
        assert!(v > 0.2 && v < 0.6, "{v}");
        p.frame(0.8, t0 + Duration::from_millis(600));
        assert!(!p.moving(0.8), "still: no more frames");
        let (w, _) = window("pulse");
        assert_eq!(w.level(), 0.0, "not listening: no level");
        assert!(!w.animating());
    }

    struct Silent;
    impl nova_brain::talk::link::Voice for Silent {
        fn send(&mut self, _: nova_ipc::Request) {}
        fn received(&mut self) -> Vec<nova_brain::talk::link::Got> {
            Vec::new()
        }
    }
}
