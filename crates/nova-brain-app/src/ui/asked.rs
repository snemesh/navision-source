// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shown chat's own question in words, over the composer (#1612): the
//! service read it off the end of the chat's answer and the chat waits for
//! the user's answer to it ([`BrainApp::shown_asks`]) — the yellow mark in
//! the sidebar and «ждёт» in «Задачи». A list of words reads it, not a
//! person: the card shows which sentence was found, whole, and its «Это не
//! вопрос» takes the wait back without a word to the agent. Nothing shows
//! when the chat waits for no such answer (a card asks in the transcript).

use super::{BrainAction, B};
use crate::words::waits as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle};

/// What a press on the card does.
#[derive(Debug, Clone, PartialEq)]
pub enum AskedAct {
    /// The card: a label, the question whole.
    Card,
    /// «Это не вопрос» for that chat.
    NotAQuestion(u64),
}

/// The head row: as tall as the small glass button that sits in it, so the
/// head's words and «Это не вопрос» share one centre line.
const HEAD: f32 = Size::S.height();
const LINE: f32 = 18.0;
/// Lines of the question at most: a question kept is up to 300 characters.
const LINES: usize = 4;
/// Inside the card on every side, and the button's distance from its corner.
const PAD: f32 = 12.0;
/// Between the head row and the question: the button never touches its words.
const BELOW_HEAD: f32 = 6.0;
/// Where the head's words and the question start, past the mark.
const TEXT_X: f32 = 30.0;
/// Between the head's words and the button.
const HEAD_GAP: f32 = 12.0;
/// Between the card and what is under it.
const GAP: f32 = 8.0;

fn style(b: &B) -> nova_paint::TextStyle {
    b.ts(13.0, 400, b.text1())
}

fn lines(b: &B, question: &str, w: f32, m: &mut dyn Measure) -> Vec<String> {
    nova_paint::wrap::lines(question, (w - TEXT_X - PAD).max(40.0), LINES, &style(b), m).lines
}

/// How tall the card is in a column `w` wide, margin included; nothing
/// when the shown chat waits for no answer in words.
pub(super) fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    match app.shown_asks() {
        Some(q) => PAD + HEAD + BELOW_HEAD + lines(b, q, w, m).len() as f32 * LINE + PAD + GAP,
        None => 0.0,
    }
}

/// The card at `r` (its height from [`height`]): the head row — the mark,
/// the words and the clear small button on the right — then the question
/// under it, the whole width of the card.
pub(super) fn card(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let (Some(question), Some(id)) = (app.shown_asks(), app.current) else { return };
    let r = RectF::new(r.x, r.y, r.w, r.h - GAP);
    b.frost("asked", r, 14.0);
    b.hit(r, BrainAction::Asked(AskedAct::Card));
    let warning = b.theme.accent.warning;
    let y = r.y + PAD;
    let dot = RectF::new(r.x + PAD + 4.0, y + (HEAD - 8.0) / 2.0, 8.0, 8.0);
    b.plate("asked-dot", dot, PlateStyle::fill(4.0, warning, warning));
    let not = Button::new(w::not_a_question(), Size::S);
    let bx = r.x + r.w - PAD - not.width(m);
    b.button("asked-not", bx, y, not, BrainAction::Asked(AskedAct::NotAQuestion(id)), m);
    let hs = b.ts(12.5, 600, b.text2());
    let room = (bx - HEAD_GAP - (r.x + TEXT_X)).max(20.0);
    b.line(r.x + TEXT_X, y, HEAD, m.ellipsize(w::asked_head(), room, &hs), hs);
    let st = style(b);
    let top = y + HEAD + BELOW_HEAD;
    for (i, l) in lines(b, question, r.w, m).into_iter().enumerate() {
        b.line(r.x + TEXT_X, top + i as f32 * LINE, LINE, l, st);
    }
}

/// What the card is to a person: its question whole, and the button.
pub(crate) fn spec(app: &BrainApp, a: &AskedAct) -> nova_app::access::Spec {
    use nova_app::access::{Role, Spec};
    match a {
        AskedAct::Card => Spec::called(Role::Label, format!("{} {}", w::asked_head(), app.shown_asks().unwrap_or_default())),
        AskedAct::NotAQuestion(_) => Spec::called(Role::Button, w::not_a_question()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{Autonomy, NewChat, Provider, SessionInfo};

    #[test]
    fn the_card_says_the_question_found_and_only_while_it_waits() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-asked.sock".into(), chat, nova_app::prints::waker());
        let mut s: SessionInfo = serde_json::from_str(r#"{"id":3,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        s.asks = Some("Скажите, вливать?".into());
        a.sessions = vec![s];
        a.current = Some(3);
        let said = spec(&a, &AskedAct::Card);
        assert!(format!("{said:?}").contains("Скажите, вливать?"), "{said:?}");
        a.sessions[0].asks = None;
        assert!(a.shown_asks().is_none());
    }

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// A text prim: where it starts and what it says.
    type At = (f32, f32, String);

    /// The button's rect, the head and where the question's lines start.
    fn laid_out(width: f32) -> (RectF, At, Vec<(f32, f32)>) {
        use crate::{draft::DraftView, select::Selection};
        use crate::ui::{brain_body, FieldSpots, Marks};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-asked-layout.sock".into(), chat, nova_app::prints::waker());
        let mut s: SessionInfo = serde_json::from_str(r#"{"id":3,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        s.asks = Some("Тумблером «Полный доступ к системе» в настройках Помощника (раздел «Безопасность»). Либо скажите — я повторю запрос.".into());
        a.sessions = vec![s];
        a.current = Some(3);
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(), drop: false,
            pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        let body = brain_body(&mut a, marks, (width, 700.0), &theme, nova_theme::Mode::Light, true, &mut Mono);
        let button = body.hits.iter().find(|h| h.action == BrainAction::Asked(AskedAct::NotAQuestion(3))).expect("the button").rect;
        let texts: Vec<_> = body.prims.iter().filter_map(|p| match p {
            nova_paint::Prim::Text { pos, text, .. } => Some((pos.0, pos.1, text.clone())),
            _ => None,
        }).collect();
        let head = texts.iter().find(|t| t.2.starts_with(&w::asked_head().chars().take(6).collect::<String>())).expect("the head").clone();
        let question = texts.iter().filter(|t| t.0 == head.0 && t.1 > head.1).map(|t| (t.0, t.1)).collect();
        (button, head, question)
    }

    #[test]
    fn the_button_keeps_to_its_row_and_off_the_question_wide_or_narrow() {
        for width in [1100.0, 420.0] {
            let (button, head, question) = laid_out(width);
            let first = question.first().expect("the question's lines");
            assert!(first.1 >= button.y + button.h + 4.0, "{width}: the question starts below the button with air: {button:?} {first:?}");
            assert!(head.0 + head.2.chars().count() as f32 * 12.5 * 0.55 <= button.x, "{width}: the head ends before it");
        }
    }
}
