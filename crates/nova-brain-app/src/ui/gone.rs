// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Over the composer: the shown chat's folder went (#1010) — its path after
//! a red ⚠, and what to do: «Пересоздать» (it was a worktree of a repository
//! that is there), «Другая папка…», «Домашняя папка». While the service
//! moves the chat, «Переношу чат…» in place of the buttons. Above the
//! problem line and the note ([`super::note`]), which say how a move went.

use super::{note::NoteAct, BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, Icon, Tint};

/// Inside the card, around its rows.
const PAD: f32 = 10.0;
/// The row of words.
const LINE: f32 = 18.0;
/// Between the words and the buttons.
const GAP: f32 = 8.0;
/// Between the card and what is under it.
const UNDER: f32 = 8.0;
/// Where the words start, past the ⚠.
const TEXT_X: f32 = 34.0;

/// How tall the card is, its margin in: nothing while the folder is there.
pub(super) fn height(app: &BrainApp) -> f32 {
    if app.folder_gone().is_some() { PAD + LINE + GAP + Size::S.height() + PAD + UNDER } else { 0.0 }
}

/// What the card says: the folder that went, from the home.
pub(crate) fn said(app: &BrainApp) -> Option<String> {
    app.folder_gone().map(|g| crate::words::folder::folder_gone(&nova_paths::xdg::tilde(&g.cwd)))
}

/// The card at `r` (its [`height`], margin included).
pub(super) fn draw(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(gone) = app.folder_gone() else { return };
    let card = RectF::new(r.x, r.y, r.w, r.h - UNDER);
    b.frost("folder-gone", card, 14.0);
    b.hit(card, BrainAction::Note(NoteAct::Gone));
    let danger = b.theme.accent.danger;
    b.icon(RectF::new(card.x + 12.0, card.y + PAD + (LINE - 14.0) / 2.0, 14.0, 14.0), Icon::Alert, danger);
    let st = b.ts(12.5, 500, b.text1());
    let said = said(app).unwrap_or_default();
    b.line(card.x + TEXT_X, card.y + PAD, LINE, m.ellipsize(&said, card.w - TEXT_X - PAD, &st), st);
    let y = card.y + PAD + LINE + GAP;
    if app.moving_folder() {
        let quiet = b.ts(12.5, 400, b.text2());
        b.line(card.x + TEXT_X, y, Size::S.height(), crate::words::folder::moving_chat().to_string(), quiet);
        return;
    }
    let home = nova_paths::xdg::home().to_string_lossy().into_owned();
    let mut buttons: Vec<(Button, BrainAction)> = Vec::new();
    if gone.remake {
        buttons.push((Button::new(crate::words::folder::remake_folder(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])), BrainAction::RemakeFolder));
    }
    buttons.push((Button::new(crate::words::folder::other_folder(), Size::S), BrainAction::Note(NoteAct::OtherFolder)));
    if home != gone.cwd {
        buttons.push((Button::new(w::home_folder(), Size::S), BrainAction::Note(NoteAct::HomeFolder)));
    }
    let mut x = card.x + TEXT_X;
    for (i, (button, action)) in buttons.into_iter().enumerate() {
        // A narrow window: what does not fit stays in the folder chip's menu.
        if x + button.width(m) > card.x + card.w - PAD {
            break;
        }
        x += b.button(&format!("folder-gone-{i}"), x, y, button, action, m) + ROW_GAP;
    }
}

#[cfg(test)]
mod tests {
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::{brain_body, BrainAction, FieldSpots, Marks};
    use nova_brain::{Autonomy, NewChat, Provider, Role, SessionInfo, State};
    use nova_app::Measure;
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
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(), drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        brain_body(a, marks, (1100.0, 700.0), &theme, Mode::Light, true, &mut Mono)
    }

    fn texts(prims: &[Prim]) -> Vec<String> {
        prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect()
    }

    /// A chat in `/gone/wt`, shown.
    fn app() -> nova_brain::BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = nova_brain::BrainApp::new("/nonexistent/nova-brain-gone.sock".into(), chat, nova_app::prints::waker());
        a.sessions = vec![SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id: 4, provider: Provider::CLAUDE, cwd: "/gone/wt".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: "Плавность".into(), state: State::Asleep, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat,
            parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }];
        a.select(4);
        a
    }

    #[test]
    fn a_chat_whose_folder_went_says_so_and_offers_the_way_out() {
        let mut a = app();
        let b = body(&mut a);
        assert!(!texts(&b.prims).iter().any(|t| t.contains("больше нет")), "nothing until the folder is looked at");
        assert!(b.hits.iter().any(|h| h.action == BrainAction::ChipMenu(nova_brain::models::Chip::Folder)), "an open chat's folder chip opens its menu");
        a.folder_looked(4, "/gone/wt".into(), Some(true));
        let b = body(&mut a);
        let shown = texts(&b.prims);
        assert!(shown.iter().any(|t| t == "Папки чата больше нет: /gone/wt"), "{shown:?}");
        assert!(shown.iter().any(|t| t == "Нет папки"), "the chip says it too: {shown:?}");
        let card = crate::ui::note::spec(&a, &crate::ui::note::NoteAct::Gone);
        assert_eq!(card.name.as_deref(), Some("Папки чата больше нет: /gone/wt"), "the tree has its words");
        use crate::ui::note::NoteAct;
        for action in [BrainAction::RemakeFolder, BrainAction::Note(NoteAct::OtherFolder), BrainAction::Note(NoteAct::HomeFolder)] {
            assert!(b.hits.iter().any(|h| h.action == action), "{action:?}");
        }
        a.folder_looked(4, "/gone/wt".into(), Some(false));
        let b = body(&mut a);
        assert!(!b.hits.iter().any(|h| h.action == BrainAction::RemakeFolder), "no repository to make it from");
        a.folder_looked(4, "/gone/wt".into(), None);
        let b = body(&mut a);
        assert!(!texts(&b.prims).iter().any(|t| t.contains("больше нет")), "there again");
    }
}
