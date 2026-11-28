// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Over the composer of a task's chat: the user's own desktop is lent to
//! this task by its dispatcher (`nova_agent::user_desk`) — until when and
//! why — with «Забрать»: the lease ends at once, and the task's next
//! desktop step goes to its testing desktop. Gone with the lease.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon};

nova_words::phrases! {
    fn lent(until: &str, why: &str) {
        ru: "Ваш стол у этой задачи до {until}: {why}",
        en: "This task has your desktop until {until}: {why}",
        uk: "Ваш стіл у цієї задачі до {until}: {why}",
        sk: "Táto úloha má vašu plochu do {until}: {why}",
    }
    fn take_back() {
        ru: "Забрать",
        en: "Take back",
        uk: "Забрати",
        sk: "Vziať späť",
    }
}

/// Inside the card, around its rows.
const PAD: f32 = 10.0;
/// The row of words.
const LINE: f32 = 18.0;
/// Between the card and what is under it.
const UNDER: f32 = 8.0;
/// Where the words start, past the icon.
const TEXT_X: f32 = 34.0;

/// Until when (wall clock) and why the shown chat holds the user's desktop.
fn lease(app: &BrainApp) -> Option<(String, &str)> {
    let l = app.current_info()?.user_desk.as_ref()?;
    let until = nova_time::local_ms(l.until).map(|t| t.strftime("%H:%M").to_string()).unwrap_or_default();
    Some((until, l.why.as_str()))
}

/// What the card says, for the tree as for the eye.
pub(crate) fn said(app: &BrainApp) -> Option<String> {
    lease(app).map(|(until, why)| lent(&until, why))
}

/// How tall the card is, its margin in: nothing while the desktop is the user's own.
pub(super) fn height(app: &BrainApp) -> f32 {
    if lease(app).is_some() { PAD + Size::S.height() + PAD + UNDER } else { 0.0 }
}

/// The card at `r` (its [`height`], margin included).
pub(super) fn draw(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(words) = said(app) else { return };
    let card = RectF::new(r.x, r.y, r.w, r.h - UNDER);
    b.frost("user-desk", card, 14.0);
    let mid = card.y + card.h / 2.0;
    b.icon(RectF::new(card.x + 12.0, mid - 7.0, 14.0, 14.0), Icon::Alert, b.theme.accent.warning);
    let button = Button::new(take_back(), Size::S);
    let bw = button.width(m);
    let st = b.ts(12.5, 500, b.text1());
    let room = card.w - TEXT_X - PAD - bw - PAD;
    b.line(card.x + TEXT_X, mid - LINE / 2.0, LINE, m.ellipsize(&words, room, &st), st);
    b.button("user-desk-take", card.x + card.w - PAD - bw, mid - Size::S.height() / 2.0, button, BrainAction::TakeDesk, m);
}

/// The button's words, for the accessibility tree.
pub(crate) fn take_back_words() -> &'static str {
    take_back()
}

#[cfg(test)]
mod tests {
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::{brain_body, BrainAction, FieldSpots, Marks};
    use nova_app::Measure;
    use nova_brain::{Autonomy, NewChat, Provider, Role, SessionInfo, State};
    use nova_paint::{Prim, TextStyle};
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn body(a: &mut nova_brain::BrainApp) -> crate::ui::Body {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(),
            drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        brain_body(a, marks, (1100.0, 700.0), &theme, Mode::Light, true, &mut Mono)
    }

    fn texts(prims: &[Prim]) -> String {
        prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_task_holding_the_users_desktop_says_until_when_and_gives_it_back() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = nova_brain::BrainApp::new("/nonexistent/nova-brain-user-desk.sock".into(), chat, nova_app::prints::waker());
        let mut info: SessionInfo = serde_json::from_str(r#"{"id":4,"provider":"claude","cwd":"/","state":"idle","title":"Окно"}"#).unwrap();
        info.role = Role::Chat;
        info.state = State::Idle;
        a.sessions = vec![info];
        a.select(4);
        let b = body(&mut a);
        assert!(!texts(&b.prims).contains("Ваш стол"), "the user's own desktop: no card");
        assert!(!b.hits.iter().any(|h| h.action == BrainAction::TakeDesk));
        a.sessions[0].user_desk = Some(nova_agent::user_desk::Lease { task: 4, by: 1, why: "закрыть окно".into(), until: 0, since: 0 });
        let b = body(&mut a);
        assert!(texts(&b.prims).contains("Ваш стол у этой задачи до") && texts(&b.prims).contains("закрыть окно"), "{}", texts(&b.prims));
        assert!(b.hits.iter().any(|h| h.action == BrainAction::TakeDesk), "«Забрать»");
    }
}
