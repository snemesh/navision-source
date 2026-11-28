// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shown chat's subtasks that wait for the user, over the composer,
//! as their actual cards (#1782): the way Claude Code lifts a subagent's
//! permission prompt into the main conversation, a task's permission, its
//! question with options or its question in words is answered right here
//! — by the user's own door, bound to that task and that card
//! ([`nova_brain::task_cards`]). Off «Автопилот» this is where the user
//! answers what the dispatcher may not.
//!
//! One card at a time on frosted glass: the task's name and «Открыть» to
//! its chat over what it asks, «1 из 3 ›» when several wait. Nothing shows
//! when none waits.

use super::transcript::cards::{fitting, tool_text};
use super::{BrainAction, B};
use crate::words::{access as a, cards as wc, transcript as wt, waits as w};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::approve::{risk, Risk};
use nova_brain::task_cards::TaskCard;
use nova_brain::{BrainApp, Decision, SessionInfo};
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, PlateStyle, TextStyle, Tint};

/// What a press on a task's card does.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskAct {
    /// «Открыть»: this task's chat, as its row in the sidebar opens it
    /// (#1795: a button of its own name, not a second row of the list).
    Open(u64),
    /// Show this task's card among several.
    Show(u64),
    /// Answer task `.0`'s card `.1`.
    Answer(u64, String, Decision),
    /// Answer task `.0`'s question `.1` with option `.2`.
    Pick(u64, String, String),
    /// «Своими словами»: the composer's next message answers task `.0`
    /// (`None`: it is the chat's own again).
    InWords(Option<u64>),
}

const PAD: f32 = 12.0;
/// The head row: as tall as the small glass buttons in it.
const HEAD: f32 = Size::S.height();
/// Between the head and what the task asks.
const BELOW_HEAD: f32 = 6.0;
const KIND: f32 = 20.0;
const LINE: f32 = 18.0;
/// Lines of what it asks at most: the rest is in the task's chat.
const LINES: usize = 4;
const OPTION_GAP: f32 = 6.0;
/// Over the buttons.
const ABOVE_BUTTONS: f32 = 8.0;
/// Where the words start, past the mark.
const TEXT_X: f32 = 30.0;
/// Between the card and what is under it.
const GAP: f32 = 8.0;

/// A task's card as laid out for a width.
struct Laid<'a> {
    task: &'a SessionInfo,
    card: TaskCard<'a>,
    /// What it asks, wrapped.
    lines: Vec<String>,
    mono: bool,
    /// A question's options in rows, when one click answers it.
    rows: Vec<Vec<String>>,
}

fn style(b: &B, mono: bool) -> TextStyle {
    if mono { b.mono(12.5, b.text1()) } else { b.ts(13.0, 400, b.text1()) }
}

fn lay<'a>(b: &B, app: &'a BrainApp, width: f32, m: &mut dyn Measure) -> Option<Laid<'a>> {
    let task = app.shown_task_card()?;
    let card = app.task_card(task)?;
    let room = (width - TEXT_X - PAD).max(40.0);
    let (text, mono) = match &card {
        TaskCard::Line(what) => (what.to_string(), false),
        TaskCard::Permission { tool, .. } => match nova_brain::elicit::read(tool) {
            Some(q) => (q.message.to_string(), false),
            None => (tool_text(tool), true),
        },
        TaskCard::Question { questions, .. } => (questions.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join("\n"), false),
        TaskCard::Asks(q) => (q.to_string(), false),
    };
    let st = style(b, mono);
    let lines = text.lines().flat_map(|l| nova_paint::wrap::lines(l, room, LINES, &st, m).lines).take(LINES).collect();
    let mut rows: Vec<Vec<String>> = Vec::new();
    if let TaskCard::Question { questions, .. } = &card {
        if let [q] = &questions[..] {
            if !q.multi {
                let mut x = room;
                for o in &q.options {
                    let bw = Button::new(&o.label, Size::S).width(m);
                    if rows.is_empty() || x + ROW_GAP + bw > room {
                        rows.push(Vec::new());
                        x = 0.0;
                    } else {
                        x += ROW_GAP;
                    }
                    x += bw;
                    rows.last_mut().expect("a row").push(o.label.clone());
                }
            }
        }
    }
    Some(Laid { task, card, lines, mono, rows })
}

/// How tall the card is in a column `w` wide, margin included; nothing
/// when no subtask waits.
pub(super) fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    lay(b, app, w, m).map_or(0.0, |l| laid_height(&l))
}

fn laid_height(l: &Laid) -> f32 {
    let kind = if matches!(l.card, TaskCard::Line(_)) { 0.0 } else { KIND };
    let options = l.rows.len() as f32 * (Size::S.height() + OPTION_GAP);
    let buttons = if matches!(l.card, TaskCard::Line(_)) { 0.0 } else { ABOVE_BUTTONS + Size::M.height() };
    PAD + HEAD + BELOW_HEAD + kind + l.lines.len() as f32 * LINE + options + buttons + PAD + GAP
}

/// The card at `r` (its height from [`height`]).
pub(super) fn card(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(l) = lay(b, app, r.w, m) else { return };
    let r = RectF::new(r.x, r.y, r.w, r.h - GAP);
    let id = l.task.id;
    b.frost("waits", r, 14.0);
    let (color, kind) = kind(b, &l.card);
    let mut y = r.y + PAD;
    // The head: the mark, the task, which of how many, «Открыть».
    let dot = RectF::new(r.x + PAD + 4.0, y + (HEAD - 8.0) / 2.0, 8.0, 8.0);
    let warning = b.theme.accent.warning;
    b.plate("waits-dot", dot, PlateStyle::fill(4.0, warning, warning));
    // The chat's own voice (#2846) has no chat to open: its card is here because it has none.
    let voice = l.task.role == nova_brain::Role::Companion;
    let mut bx = r.x + r.w - PAD;
    if !voice {
        let open = Button::new(w::open(), Size::S);
        bx -= open.width(m);
        b.button("waits-open", bx, y, open, BrainAction::TaskCard(TaskAct::Open(id)), m);
    }
    let waiting = app.task_cards_waiting();
    if waiting.len() > 1 {
        let at = waiting.iter().position(|s| s.id == id).unwrap_or(0);
        let next = waiting[(at + 1) % waiting.len()].id;
        let label = w::of(at + 1, waiting.len());
        let more = Button::new(&label, Size::S);
        bx -= more.width(m) + ROW_GAP;
        b.button("waits-next", bx, y, more, BrainAction::TaskCard(TaskAct::Show(next)), m);
    }
    let hs = b.ts(12.5, 600, b.text2());
    let room = (bx - 12.0 - (r.x + TEXT_X)).max(20.0);
    let head = if voice { w::voice_waits().to_string() } else { w::task_waits(&nova_brain::title::shown(&l.task.title)) };
    b.line(r.x + TEXT_X, y, HEAD, m.ellipsize(&head, room, &hs), hs);
    y += HEAD + BELOW_HEAD;
    if !matches!(l.card, TaskCard::Line(_)) {
        // Its risk's colour, as the task's own card has it.
        let body = RectF::new(r.x + 1.0, y + 2.0, 3.0, r.y + r.h - PAD - y - 4.0);
        b.plate("waits-bar", body, PlateStyle::fill(1.5, color, color));
        let ks = b.ts(13.0, 600, if color == b.theme.accent.agent_from { b.text1() } else { color });
        b.line(r.x + TEXT_X, y, KIND, m.ellipsize(&kind, r.w - TEXT_X - PAD, &ks), ks);
        y += KIND;
    }
    let st = style(b, l.mono);
    for line in &l.lines {
        b.line(r.x + TEXT_X, y, LINE, line.clone(), st);
        y += LINE;
    }
    if let TaskCard::Question { approval, .. } = &l.card {
        for row in &l.rows {
            let mut x = r.x + TEXT_X;
            for label in row {
                let act = BrainAction::TaskCard(TaskAct::Pick(id, approval.to_string(), label.clone()));
                x += b.button("waits-option", x, y, Button::new(label, Size::S), act, m) + ROW_GAP;
            }
            y += Size::S.height() + OPTION_GAP;
        }
    }
    y += ABOVE_BUTTONS;
    buttons(b, app, &l, RectF::new(r.x + TEXT_X, y, r.w - TEXT_X - PAD, Size::M.height()), m);
}

/// The colour of the card's bar and the words over what it asks.
fn kind(b: &B, card: &TaskCard) -> (nova_theme::Color, String) {
    let calm = b.theme.accent.agent_from;
    match card {
        TaskCard::Permission { tool, .. } => match (nova_brain::elicit::read(tool), risk(tool)) {
            (Some(q), _) => (calm, wc::server_asks(q.server)),
            (None, (Risk::Low, _)) => (calm, w::asks_leave().to_string()),
            (None, (Risk::Root, why)) => (b.theme.accent.warning, wc::allow_agent_why(why)),
            (None, (Risk::Danger, why)) => (b.theme.accent.danger, wc::danger(why)),
        },
        TaskCard::Question { .. } => (calm, wt::agent_asks().to_string()),
        TaskCard::Asks(_) => (calm, w::asks_in_words().to_string()),
        TaskCard::Line(_) => (calm, String::new()),
    }
}

/// The card's buttons in the row `r`, as in the task's own chat.
fn buttons(b: &mut B, app: &BrainApp, l: &Laid, r: RectF, m: &mut dyn Measure) {
    let id = l.task.id;
    let answer = |approval: &str, d| BrainAction::TaskCard(TaskAct::Answer(id, approval.to_string(), d));
    let in_words = app.task_replying().is_some_and(|s| s.id == id);
    let words = |b: &mut B, x: f32, m: &mut dyn Measure| {
        let (label, act) = if in_words { (w::in_words_cancel(), TaskAct::InWords(None)) } else { (w::in_words(), TaskAct::InWords(Some(id))) };
        let button = Button::new(label, Size::M);
        let button = if in_words { button.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { button };
        b.button("waits-words", x, r.y, button, BrainAction::TaskCard(act), m)
    };
    let mut x = r.x;
    match &l.card {
        // A program's own question takes «Разрешить» in the task's chat, once it could be read there.
        TaskCard::Permission { approval, tool, .. } if nova_brain::elicit::read(tool).is_some() => {
            b.button("waits-deny", x, r.y, Button::new(wc::decline(), Size::M), answer(approval, Decision::Deny), m);
        }
        TaskCard::Permission { approval, tool, .. } => {
            let danger = risk(tool).0 == Risk::Danger;
            let tint = if danger { b.theme.accent.danger } else { b.theme.accent.chosen[1] };
            let labels = [a::allow(), a::allow_session(), a::deny()];
            let (labels, size) = fitting(labels, labels, r.w, m);
            x += b.button("waits-allow", x, r.y, Button::new(labels[0], size).tint(Tint::Accent(tint)), answer(approval, Decision::Allow), m) + ROW_GAP;
            x += b.button("waits-session", x, r.y, Button::new(labels[1], size), answer(approval, Decision::AllowSession), m) + ROW_GAP;
            b.button("waits-deny", x, r.y, Button::new(labels[2], size), answer(approval, Decision::Deny), m);
        }
        TaskCard::Question { approval, .. } => {
            x += words(b, x, m) + ROW_GAP;
            b.button("waits-deny", x, r.y, Button::new(wt::skip(), Size::M), answer(approval, Decision::Deny), m);
        }
        TaskCard::Asks(_) => drop(words(b, x, m)),
        TaskCard::Line(_) => {}
    }
}

/// What a press on the card is to a person. «Разрешить» and an option are
/// told but cannot be pressed through the accessibility bus, which agents
/// in their cage reach: a press there would be an agent answering for the
/// user what the dispatcher may not (as the task's own card). Refusing is
/// anyone's.
pub(crate) fn spec(app: &BrainApp, act: &TaskAct) -> nova_app::access::Spec {
    use nova_app::access::{Role, Spec};
    let title = |id: &u64| app.sessions.iter().find(|s| s.id == *id).map_or_else(String::new, |s| nova_brain::title::shown(&s.title));
    match act {
        // Opening a chat is anyone's: it answers nothing.
        TaskAct::Open(id) => Spec::called(Role::Button, w::open_task(&title(id))),
        TaskAct::Show(id) => Spec::called(Role::Button, w::task_waits(&title(id))),
        TaskAct::Answer(_, _, d) => {
            let label = match d {
                Decision::Allow => a::allow(),
                Decision::AllowSession => a::allow_session(),
                Decision::Deny => a::deny(),
            };
            Spec::called(Role::Button, label).disabled(*d != Decision::Deny)
        }
        TaskAct::Pick(_, _, label) => Spec::called(Role::Button, label.as_str()).disabled(true),
        TaskAct::InWords(Some(_)) => Spec::called(Role::Button, w::in_words()),
        TaskAct::InWords(None) => Spec::called(Role::Button, w::in_words_cancel()),
    }
}

/// What a press does to the app; the window turns [`TaskAct::Open`] into
/// the sidebar row's own action (`window::act`).
pub(crate) fn act(app: &mut BrainApp, act: TaskAct) {
    match act {
        TaskAct::Open(id) => app.show_chat(id),
        TaskAct::Show(id) => app.show_task_card(id),
        TaskAct::Answer(id, approval, d) => app.answer_task_card(id, &approval, d),
        TaskAct::Pick(id, approval, label) => app.reply_task_card(id, &approval, vec![label]),
        TaskAct::InWords(id) => app.reply_task_in_words(id),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::tests::{app, marks, theme, Mono};
    use crate::ui::{brain_body, FieldSpots, TranscriptRows};
    use nova_agent::{Brief, Waiting};
    use nova_brain::{Autonomy, Provider, Role, State, Tool};
    use nova_theme::Mode;

    fn info(id: u64, parent: Option<u64>, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask,
            effort: None, profile: None, title: format!("задача {id}"), state, agent_session: None, created: 0, updated: 0, plan: None,
            role: Role::Chat, parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None,
            resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn hits(a: &mut BrainApp) -> Vec<BrainAction> {
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 760.0), &theme(), Mode::Light, true, &mut Mono);
        body.hits.into_iter().map(|h| h.action).collect()
    }

    fn briefed(a: &mut BrainApp, id: u64, tool: Tool) {
        let w = Waiting { tool: Some(tool), ..Waiting::new("a1", "…", None) };
        let s = a.sessions.iter().find(|s| s.id == id).unwrap().clone();
        a.task_card_briefed(id, Some(&Brief { pending: vec![w], ..Brief::of(&s, &[], &[]) }));
    }

    /// A dispatcher shown, its tasks 2 and 3 waiting.
    fn dispatcher() -> BrainApp {
        let mut a = app();
        a.sessions = vec![SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Idle) }, info(2, Some(1), State::Waiting), info(3, Some(1), State::Waiting)];
        a.select(1);
        a
    }

    #[test]
    fn a_tasks_permission_card_answers_that_task_in_the_dispatchers_chat() {
        let mut a = dispatcher();
        let shown = hits(&mut a);
        assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Open(2))), "«Открыть» stays");
        assert!(!shown.iter().any(|h| matches!(h, BrainAction::TaskCard(TaskAct::Answer(..)))), "no buttons before the card whole came");
        briefed(&mut a, 2, Tool::Command { command: "cargo test".into(), cwd: None });
        let shown = hits(&mut a);
        for d in [Decision::Allow, Decision::AllowSession, Decision::Deny] {
            assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Answer(2, "a1".into(), d))), "{d:?}");
        }
        assert!(!shown.iter().any(|h| matches!(h, BrainAction::Answer(..))), "nothing answers the dispatcher's own chat");
        assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Show(3))), "«1 из 2 ›» shows the next");
        act(&mut a, TaskAct::Show(3));
        assert_eq!(a.shown_task_card().map(|s| s.id), Some(3));
    }

    /// #2846: the secretary's own card, in its dispatcher's chat: answered to the secretary, with no chat to open.
    #[test]
    fn the_voices_own_card_is_answered_in_the_chat_it_speaks_for() {
        let mut a = app();
        a.sessions = vec![SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Working) }];
        let voice = SessionInfo { role: Role::Companion, voice_of: Some(1), ..info(9, None, State::Waiting) };
        a.with_voice(voice.clone());
        a.select(1);
        let w = Waiting { tool: Some(Tool::Other { name: "nova · screenshot".into(), input: serde_json::json!({}) }), ..Waiting::new("a1", "…", None) };
        a.task_card_briefed(9, Some(&Brief { pending: vec![w], ..Brief::of(&voice, &[], &[]) }));
        let shown = hits(&mut a);
        for d in [Decision::Allow, Decision::Deny] {
            assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Answer(9, "a1".into(), d))), "{d:?}: {shown:?}");
        }
        assert!(!shown.contains(&BrainAction::TaskCard(TaskAct::Open(9))), "a voice has no chat to open");
    }

    #[test]
    fn a_tasks_question_is_answered_by_its_options_or_in_words() {
        let mut a = dispatcher();
        let input = serde_json::json!({"questions": [{"question": "Как делаем?", "options": [{"label": "Как в макете"}, {"label": "Проще"}]}]});
        briefed(&mut a, 2, Tool::Other { name: nova_brain::QUESTION_TOOL.into(), input });
        let shown = hits(&mut a);
        for label in ["Как в макете", "Проще"] {
            assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Pick(2, "a1".into(), label.into()))), "{label}");
        }
        assert!(shown.contains(&BrainAction::TaskCard(TaskAct::InWords(Some(2)))));
        assert!(shown.contains(&BrainAction::TaskCard(TaskAct::Answer(2, "a1".into(), Decision::Deny))), "«Не отвечать»");
        act(&mut a, TaskAct::InWords(Some(2)));
        assert!(hits(&mut a).contains(&BrainAction::TaskCard(TaskAct::InWords(None))), "pressed: it says the composer writes to the task");
    }

    #[test]
    fn an_agent_on_the_accessibility_bus_may_refuse_but_never_allow() {
        let a = dispatcher();
        let spec = |act| format!("{:?}", spec(&a, &act));
        assert!(spec(TaskAct::Answer(2, "a1".into(), Decision::Allow)).contains("disabled: true"));
        assert!(spec(TaskAct::Answer(2, "a1".into(), Decision::AllowSession)).contains("disabled: true"));
        assert!(spec(TaskAct::Pick(2, "a1".into(), "Проще".into())).contains("disabled: true"));
        assert!(spec(TaskAct::Answer(2, "a1".into(), Decision::Deny)).contains("disabled: false"));
    }

    /// #1795: «Открыть» is a button named so, and the task's list item is
    /// the sidebar's row alone — not a second one on the card.
    #[test]
    fn open_on_the_card_is_a_button_not_a_second_row_of_the_list() {
        let mut a = dispatcher();
        briefed(&mut a, 2, Tool::Command { command: "cargo test".into(), cwd: None });
        let specs: Vec<_> = hits(&mut a).iter().filter_map(|h| crate::window::access::spec(&a, false, h).map(|s| (h.clone(), s))).collect();
        let open: Vec<_> = specs.iter().filter(|(h, _)| *h == BrainAction::TaskCard(TaskAct::Open(2))).collect();
        assert_eq!(open.len(), 1, "one «Открыть»");
        let s = format!("{:?}", open[0].1);
        assert!(s.contains("Button") && s.contains("Открыть задачу «Задача 2»") && s.contains("disabled: false"), "{s}");
        let rows = specs.iter().filter(|(_, s)| format!("{s:?}").contains("ListItem") && format!("{s:?}").contains("\"Задача 2\"")).count();
        assert_eq!(rows, 1, "the task's row is the sidebar's alone");
        act(&mut a, TaskAct::Open(2));
        assert_eq!(a.current, Some(2), "a press opens the task's chat");
    }
}
