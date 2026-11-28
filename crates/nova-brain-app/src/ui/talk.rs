// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разговор» in the window: the composer's microphone button that turns
//! it on (quiet, a glyph alone) and, while talking, «Завершить» with the
//! microphone's level; the line in the composer that says where talk is
//! (Слушаю · Диспетчер думает · Отвечаю…) in place of the placeholder;
//! and over the composer only what must be read: the first-use hint and
//! what went wrong, with the way to Settings → Голос. The voice talks to
//! whom it was turned on with (a chat, a project's dispatcher, the desktop's
//! dispatcher) whatever chat is shown after; «Голос: …» says whom and switches.

use crate::words::talk as w;
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::talk::Phase;
use nova_brain::BrainApp;
use nova_paint::button::{Size, ICON};
use nova_paint::{Button, Icon, PlateStyle, Tint};
use nova_theme::Color;

/// What a region of «Разговор» does.
#[derive(Debug, Clone, PartialEq)]
pub enum TalkAction {
    /// The composer's button, and ⌘⇧R.
    Toggle,
    /// Settings → Голос.
    Settings,
    /// «Понятно» under the first-use hint.
    HintSeen,
    /// The × of a message left after talk went off.
    Dismiss,
    /// «Голос: …»: talk about the chat or with the dispatcher.
    Switch,
    /// The composer's button while the user paused the microphone: it is back.
    MicOn,
}

const NOTE: f32 = 40.0;
/// A status line at least this wide keeps «Голос: …» beside the user's words.
const WIDE: f32 = 640.0;
const HINT_LINE: f32 = 18.0;

/// Where talk is, in a word or two, and what the user can do now;
/// `chat`: talking about a chat, not with the dispatcher.
pub fn phase_words(phase: Phase, chat: bool) -> (&'static str, &'static str) {
    match phase {
        Phase::Off => ("", ""),
        Phase::Starting => (w::mic_on(), ""),
        Phase::Listening => (w::listening(), w::listening_help()),
        Phase::Thinking if chat => (w::thinking_chat(), w::thinking_help()),
        Phase::Thinking => (w::thinking(), w::thinking_help()),
        Phase::Speaking => (w::speaking(), w::speaking_help()),
        Phase::Paused => (w::paused(), w::paused_help()),
        Phase::Held => (w::held(), w::held_help()),
    }
}

fn phase_color(b: &B, phase: Phase) -> Color {
    let a = &b.theme.accent;
    match phase {
        Phase::Off => b.text2().with_alpha(0.5),
        Phase::Starting | Phase::Paused | Phase::Held => a.warning,
        Phase::Listening => a.success,
        Phase::Thinking => a.agent_from,
        Phase::Speaking => a.nova,
    }
}

/// The composer's button: round with the microphone while off, as wide
/// as «Завершить» with the level beside it while talking.
pub(super) fn button_width(b: &B, app: &BrainApp, m: &mut dyn Measure) -> f32 {
    if app.talk_phase() == Phase::Off {
        return super::g::SEND;
    }
    let st = b.ts(13.0, 500, b.text1());
    m.text_width(label(app.talk_phase()), &st) + ICON + Size::M.gap() + 2.0 * Size::M.pad()
}

/// The words of the composer's button while talking: «Завершить», or
/// «Включить» while the microphone is paused.
fn label(phase: Phase) -> &'static str {
    if phase == Phase::Held { w::mic_on_button() } else { w::end() }
}

/// The button at `r`; `pulse`: the microphone's level as shown, 0–1.
/// While the user paused the microphone it is crossed out, and a click
/// brings it back.
pub(super) fn button(b: &mut B, app: &BrainApp, r: RectF, pulse: f32, m: &mut dyn Measure) {
    let phase = app.talk_phase();
    let action = if phase == Phase::Held { TalkAction::MicOn } else { TalkAction::Toggle };
    b.round("talk-button", r, Tint::Clear, false, BrainAction::Talk(action));
    if phase == Phase::Off {
        // Quiet like the paperclip beside it; its tooltip names it.
        let o = (r.w - ICON) / 2.0;
        b.icon(RectF::new(r.x + o, r.y + (r.h - ICON) / 2.0, ICON, ICON), Icon::Mic, b.text2());
        return;
    }
    let st = b.ts(13.0, 500, b.text1());
    let word = label(phase);
    let w = ICON + Size::M.gap() + m.text_width(word, &st);
    let x = r.x + (r.w - w) / 2.0;
    let icon = RectF::new(x, r.y + (r.h - ICON) / 2.0, ICON, ICON);
    let color = phase_color(b, phase);
    if phase == Phase::Held {
        b.icon(icon, Icon::MicOff, color);
    } else if phase == Phase::Listening {
        bars(b, icon, pulse, color);
    } else {
        let d = 8.0;
        b.plate("talk-dot", RectF::new(icon.x + (ICON - d) / 2.0, icon.y + (ICON - d) / 2.0, d, d), PlateStyle::fill(d / 2.0, color, color));
    }
    b.line(x + ICON + Size::M.gap(), r.y - 0.5, r.h, word, st);
}

/// The level as three bars in `r`.
pub(super) fn bars(b: &mut B, r: RectF, level: f32, ink: Color) {
    let w = 3.0;
    let gap = (r.w - 3.0 * w) / 2.0;
    for (i, k) in [0.55, 1.0, 0.7].into_iter().enumerate() {
        let h = (4.0 + (r.h - 4.0) * (0.15 + 0.85 * level) * k).min(r.h);
        let bar = RectF::new(r.x + i as f32 * (w + gap), r.y + (r.h - h) / 2.0, w, h);
        b.plate("talk-bar", bar, PlateStyle::fill(w / 2.0, ink, ink));
    }
}

/// Where talk is, on the composer's first line at `(x, y)`, `w` wide and
/// `h` high, in place of the placeholder: a dot of the phase's colour,
/// its words, and what to do in the secondary colour.
pub(super) fn status(b: &mut B, app: &BrainApp, x: f32, y: f32, w: f32, h: f32, m: &mut dyn Measure) {
    // The user's own words come first (#1699): the phase says itself in a
    // word, and on a short line whom the voice talks with gives way to them.
    let words = app.talk.caption.shown().is_some();
    let w = if words && w < WIDE { w } else { w - switch(b, app, x + w, y, h, m) };
    let phase = app.talk_phase();
    let color = phase_color(b, phase);
    let d = 8.0;
    b.plate("talk-state", RectF::new(x, y + (h - d) / 2.0, d, d), PlateStyle::fill(d / 2.0, color, color));
    let x = x + d + 8.0;
    let (word, help) = phase_words(phase, app.talk_about().is_some());
    let word = if words && phase == Phase::Thinking { w::thinking_short() } else { word };
    let ws = b.ts(14.0, 600, b.text1());
    let word_w = m.text_width(word, &ws);
    b.line(x, y, h, m.ellipsize(word, w - d - 8.0, &ws), ws);
    let mut help = help.to_string();
    if app.talk.state.echo_uncancelled() {
        help.push_str(w::no_echo_cancel());
    }
    let room = w - d - 8.0 - word_w;
    // The user's own words, while heard and until the chat shows them, in the help's place.
    if super::talk_capsule::capsule(b, app, x + word_w + 10.0, y, room - 10.0, h, m) {
        return;
    }
    if room > 40.0 && !help.is_empty() {
        let hs = b.ts(14.0, 400, b.text2());
        b.line(x + word_w, y, h, m.ellipsize(&help, room, &hs), hs);
    }
}

/// Whom the voice talks with, at the right end `right` of the status line
/// while talking: «Голос: эта задача», «Голос: Диспетчер NovaOS» or
/// «Голос: Диспетчер рабочего стола»; pressed, it switches (dead when there
/// is nowhere to). The width it takes (with its gap), 0 when not shown.
fn switch(b: &mut B, app: &BrainApp, right: f32, y: f32, h: f32, m: &mut dyn Measure) -> f32 {
    if !app.talk.state.on() {
        return 0.0;
    }
    let label = match (app.talk_about(), app.talk_project()) {
        (Some(_), _) => w::about_chat().to_string(),
        (None, Some(project)) => w::about_project(&project),
        (None, None) => w::about_desk().to_string(),
    };
    let button = Button::new(&label, Size::S).icon(Icon::Mic).disabled(!app.talk_can_switch());
    let bw = button.width(m);
    b.button("talk-switch", right - bw, y + (h - Size::S.height()) / 2.0, button, BrainAction::Talk(TalkAction::Switch), m);
    bw + 10.0
}

/// The hint's lines at `w`.
fn hint_lines(b: &B, w: f32, m: &mut dyn Measure) -> Vec<std::ops::Range<usize>> {
    let st = b.ts(12.5, 400, b.text2());
    nova_paint::wrap::ranges(&nova_app::keys::caption(w::hint()), w, &st, m)
}

/// How tall the panel over the composer is (with its margin), `w` wide:
/// what went wrong, else the first-use hint while talking, else nothing.
/// The talk itself is in the chat ([`nova_brain::Item::Voice`]).
pub(super) fn panel_height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let t = &app.talk.state;
    if t.status.is_some() {
        NOTE + 8.0
    } else if t.on() && !app.talk.prefs.hint_seen {
        hint_lines(b, w - 32.0, m).len() as f32 * HINT_LINE + Size::S.height() + 26.0 + 8.0
    } else {
        0.0
    }
}

/// The panel at `r` (its height from [`panel_height`], margin included).
pub(super) fn panel(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let r = RectF::new(r.x, r.y, r.w, r.h - 8.0);
    b.frost("talk-panel", r, 16.0);
    b.hit(r, BrainAction::Composer);
    let inner = RectF::new(r.x + 16.0, r.y + 10.0, r.w - 32.0, r.h - 10.0);
    if app.talk.state.status.is_some() {
        note(b, app, r, m);
    } else {
        hint(b, inner, m);
    }
}

/// The first-use hint and «Понятно» in `r`.
fn hint(b: &mut B, r: RectF, m: &mut dyn Measure) {
    let st = b.ts(12.5, 400, b.text2());
    let mut y = r.y;
    let hint = nova_app::keys::caption(w::hint());
    for std::ops::Range { start: a, end: z } in hint_lines(b, r.w, m) {
        b.line(r.x, y, HINT_LINE, hint[a..z].trim(), st);
        y += HINT_LINE;
    }
    let ok = Button::new(w::got_it(), Size::S);
    b.button("talk-hint-ok", r.x, y + 6.0, ok, BrainAction::Talk(TalkAction::HintSeen), m);
}

/// Something went wrong: why, the way to Settings → Голос, and × once talk is off.
fn note(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(status) = &app.talk.state.status else { return };
    let on = app.talk.state.on();
    let cy = r.y + r.h / 2.0;
    let d = b.theme.accent.danger;
    b.plate("talk-note-dot", RectF::new(r.x + 14.0, cy - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, d, d));
    let mut right = r.x + r.w - 10.0;
    if !on {
        let x = RectF::new(right - 22.0, cy - 11.0, 22.0, 22.0);
        b.icon(RectF::new(x.x + 5.0, x.y + 5.0, 12.0, 12.0), Icon::Close, b.text2());
        b.hit(x, BrainAction::Talk(TalkAction::Dismiss));
        right -= 30.0;
    }
    let s = Button::new(w::voice_settings(), Size::S).icon(Icon::Gear).tint(Tint::Accent(b.theme.accent.chosen[1]));
    right -= s.width(m);
    b.button("talk-note-settings", right, cy - Size::S.height() / 2.0, s, BrainAction::Talk(TalkAction::Settings), m);
    let st = b.ts(12.5, 500, b.text1());
    let room = right - 12.0 - (r.x + 30.0);
    let text = if on { status.clone() } else { w::off(status) };
    b.line(r.x + 30.0, r.y, r.h, m.ellipsize(&text, room, &st), st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::{brain_body, FieldSpots, Marks};
    use nova_agent::profiles::{MemoryKeyring, Profiles};
    use nova_brain::talk::{link::Socket, prefs::Prefs, Heard};
    use std::sync::Arc;
    use nova_brain::{Autonomy, NewChat, Provider};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        // Not the user's profiles or keyring, talk.json or compositor: first
        // use on any machine, and nothing is kept.
        let store = Profiles::new("/nonexistent/nova-brain-talk-ui/profiles.json".into(), Arc::new(MemoryKeyring::default()));
        let mut a = BrainApp::with_profiles("/nonexistent/nova-brain-talk-ui.sock".into(), chat, Arc::new(|| {}), store);
        let voice = Socket::at("/nonexistent/nova-brain-talk-ui/comp.sock".into(), Arc::new(|| {}));
        a.set_voice(Box::new(voice), Prefs::default(), "/nonexistent/nova-brain-talk-ui/talk.json".into());
        a
    }

    fn body(a: &mut BrainApp) -> crate::ui::Body {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(), drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        brain_body(a, marks, (1100.0, 700.0), &theme, Mode::Light, true, &mut Mono)
    }

    fn texts(prims: &[nova_paint::Prim]) -> Vec<String> {
        prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn off_a_microphone_on_finish_and_the_composer_says_where_talk_is() {
        let mut a = app();
        a.talk.prefs.hint_seen = true;
        let b = body(&mut a);
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Talk(TalkAction::Toggle)), "the button is there");
        let shown = texts(&b.prims);
        assert!(!shown.iter().any(|t| t == w::end()), "off: a glyph alone: {shown:?}");
        assert!(!b.prims.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("talk-panel"))), "no panel while off");
        a.talk.state.toggle(0);
        let shown = texts(&body(&mut a).prims);
        assert!(shown.iter().any(|t| t == w::end()), "{shown:?}");
        assert!(shown.iter().any(|t| t == w::mic_on()), "{shown:?}");
        a.talk.state.heard(&Heard::Listening { state: nova_brain::talk::ListenState::On, echo: None, reason: None }, false, std::time::Instant::now());
        let b = body(&mut a);
        let shown = texts(&b.prims);
        assert_eq!(shown.iter().filter(|t| *t == w::listening()).count(), 1, "said once, in the composer: {shown:?}");
        assert!(shown.iter().any(|t| t.starts_with(" — говорите")), "{shown:?}");
        assert!(!shown.iter().any(|t| t.contains("Поставьте задачу")), "in place of the placeholder");
        assert!(!b.prims.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("talk-panel"))), "nothing over the composer");
        a.talk.state.heard(&Heard::Listening { state: nova_brain::talk::ListenState::Paused, echo: None, reason: None }, false, std::time::Instant::now());
        assert!(texts(&body(&mut a).prims).iter().any(|t| t == w::paused()));
    }

    #[test]
    fn the_hint_shows_on_first_use_and_a_failure_offers_settings() {
        let mut a = app();
        a.talk.state.toggle(0);
        let b = body(&mut a);
        assert!(texts(&b.prims).iter().any(|t| t.starts_with("Разговор голосом")), "the hint");
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Talk(TalkAction::HintSeen)));
        // Off with why: the message, the way to Settings → Голос, and ×.
        a.talk.state.stop(Some("Нет ключа Soniox: добавьте его в «Настройки → Диктовка»".into()));
        let b = body(&mut a);
        assert!(texts(&b.prims).iter().any(|t| t.starts_with("Разговор выключен: Нет ключа")), "{:?}", texts(&b.prims));
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Talk(TalkAction::Settings)));
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Talk(TalkAction::Dismiss)));
    }
    /// #1699: while the agent thinks the user's words show in the line,
    /// in the help's place, the phase word kept; said, they stay green until
    /// the chat has them — and a screen reader or an agent reads them too.
    #[test]
    fn the_users_words_show_in_the_talk_line_in_the_helps_place() {
        let mut a = app();
        a.talk.prefs.hint_seen = true;
        a.talk.state.toggle(0);
        a.talk.state.heard(&Heard::Listening { state: nova_brain::talk::ListenState::On, echo: None, reason: None }, false, std::time::Instant::now());
        a.talk.caption.hear("а если там тот же тест что вчера", " что вчера");
        let b = body(&mut a);
        let shown = texts(&b.prims);
        let capsule = |b: &crate::ui::Body, id: &str| b.prims.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id: i, .. } if i.contains(id)));
        assert!(capsule(&b, "-talk-capsule-0"), "{shown:?}");
        // Settled and tail apart; short of room, the newest words are kept.
        assert!(shown.iter().any(|t| t.ends_with("тест")) && shown.iter().any(|t| t == " что вчера"), "{shown:?}");
        assert!(shown.iter().any(|t| t == w::listening()), "the phase stays: {shown:?}");
        assert!(!shown.iter().any(|t| t.starts_with(" — говорите")), "the help gives way: {shown:?}");
        assert!(b.said.iter().any(|s| s.text == "Слышу: а если там тот же тест что вчера"), "told");
        a.talk.caption.quiet();
        a.talk.caption.sent(12, "А если там тот же тест?", 0);
        a.talk.caption.sent(12, "И поезд.", 0);
        let b = body(&mut a);
        assert!(b.said.iter().any(|s| s.text == "Принято, в чат после ответа: И поезд."));
        assert!(capsule(&b, "talk-capsule-more") && texts(&b.prims).iter().any(|t| t == "+1"), "one more on the way");
        a.talk.caption.landed(Some(12), &[]);
        a.talk.caption.rested(12);
        let shown = texts(&body(&mut a).prims);
        assert!(shown.iter().any(|t| t.starts_with(" — говорите")), "in the chat: the line is as before: {shown:?}");
        // #1115: a phrase taken for the speakers' echo shows in the line, not sent.
        a.talk.caption.echo("Сборка зелёная", std::time::Instant::now());
        let b = body(&mut a);
        assert!(capsule(&b, "-talk-capsule-0") && texts(&b.prims).iter().any(|t| t == "Похоже на эхо: «Сборка зелёная»"), "{:?}", texts(&b.prims));
        assert!(b.said.iter().any(|s| s.text == "Похоже на эхо: «Сборка зелёная»"), "told");
    }

}
