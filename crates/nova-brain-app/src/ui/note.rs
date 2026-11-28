// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The line over the composer, under the card of a chat folder that went
//! ([`super::gone`]): a problem ([`BrainApp::status`]) in red,
//! one line, as it always was; else what just became of a chat
//! ([`BrainApp::note`]: archived, kept worktree, back from the archive) on
//! a quiet card in plain ink, wrapped whole, with its × (#835: that note
//! was the red line, cut with «…»). Both are in the accessibility tree
//! whole: a reader and an agent get what the eye gets.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press on the line does.
#[derive(Debug, Clone, PartialEq)]
pub enum NoteAct {
    /// The red line: a label, its whole text.
    Trouble,
    /// The note's card: a label, its whole text.
    Card,
    /// The note's ×.
    Dismiss,
    /// The card of the chat's folder that went ([`super::gone`]): a label, its words.
    Gone,
    /// Its «Другая папка…»: the folder chooser.
    OtherFolder,
    /// Its «Домашняя папка»: the chat moves to the home.
    HomeFolder,
}

/// The red line's height.
const TROUBLE: f32 = 24.0;
/// A line of the note.
const LINE: f32 = 18.0;
/// Lines of a note at most: the kept worktree's reason is the longest.
const LINES: usize = 4;
/// The card's padding above and below its words.
const PAD: f32 = 8.0;
/// Between the card and the composer.
const UNDER: f32 = 6.0;
/// Where the words start, past the clock.
const TEXT_X: f32 = 32.0;
/// What the × takes at the right.
const CLOSE_W: f32 = 30.0;

fn style(b: &B) -> nova_paint::TextStyle {
    b.ts(12.5, 400, b.text1())
}

/// The note's lines in a card `w` wide.
fn lines(b: &B, app: &BrainApp, note: &str, w: f32, m: &mut dyn Measure) -> Vec<String> {
    // Room for «Вернуть» beside the × when the note has it.
    let undo = if app.undo_count().is_some() { m.text_width(nova_brain::words::shelf::undo(), &b.ts(12.5, 600, b.text1())) + 20.0 } else { 0.0 };
    nova_paint::wrap::lines(note, (w - TEXT_X - CLOSE_W - undo).max(40.0), LINES, &style(b), m).lines
}

/// How tall the line is in a column `w` wide, its margin in: nothing
/// when there is nothing to say.
pub(super) fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    // The folder that went stands over them ([`super::gone`]).
    super::gone::height(app) + super::user_desk::height(app) + match (&app.status, app.note()) {
        (Some(_), _) => TROUBLE,
        (None, Some(note)) => lines(b, app, note, w, m).len() as f32 * LINE + 2.0 * PAD + UNDER,
        (None, None) => 0.0,
    }
}

/// Draw it in `r` (its [`height`]).
pub(super) fn draw(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let gone = super::gone::height(app);
    if gone > 0.0 {
        super::gone::draw(b, app, RectF::new(r.x, r.y, r.w, gone), m);
    }
    let r = RectF::new(r.x, r.y + gone, r.w, r.h - gone);
    // The user's desktop lent to this task, under the folder that went ([`super::user_desk`]).
    let desk = super::user_desk::height(app);
    if desk > 0.0 {
        super::user_desk::draw(b, app, RectF::new(r.x, r.y, r.w, desk), m);
    }
    let r = RectF::new(r.x, r.y + desk, r.w, r.h - desk);
    if let Some(s) = &app.status {
        // The pick's hint is no trouble: in plain ink.
        let ink = if app.picking() { b.text2() } else { b.theme.accent.danger };
        let ss = b.ts(12.5, 500, ink);
        let line = RectF::new(r.x + 6.0, r.y - 2.0, r.w - 12.0, r.h);
        b.line(line.x, line.y, line.h, m.ellipsize(s, line.w, &ss), ss);
        b.hit(line, BrainAction::Note(NoteAct::Trouble));
        return;
    }
    let Some(note) = app.note() else { return };
    let card = RectF::new(r.x, r.y, r.w, r.h - UNDER);
    b.frost("note", card, 12.0);
    b.hit(card, BrainAction::Note(NoteAct::Card));
    let quiet = b.p.text_tertiary;
    b.icon(RectF::new(card.x + 12.0, card.y + PAD + (LINE - 13.0) / 2.0, 13.0, 13.0), Icon::Clock, quiet);
    let st = style(b);
    for (i, l) in lines(b, app, note, r.w, m).into_iter().enumerate() {
        b.line(card.x + TEXT_X, card.y + PAD + i as f32 * LINE, LINE, l, st);
    }
    let x = RectF::new(card.x + card.w - CLOSE_W + 4.0, card.y + PAD + (LINE - 22.0) / 2.0, 22.0, 22.0);
    b.icon(RectF::new(x.x + 5.0, x.y + 5.0, 12.0, 12.0), Icon::Close, b.text2());
    b.hit(x, BrainAction::Note(NoteAct::Dismiss));
    // What it says was put away comes back on its «Вернуть», before the × ([`super::shelf`]).
    if app.undo_count().is_some() {
        let st = b.ts(12.5, 600, b.theme.accent.chosen[1]);
        let word = nova_brain::words::shelf::undo();
        let w = m.text_width(word, &st) + 12.0;
        let undo = RectF::new(x.x - 8.0 - w, card.y + PAD + (LINE - 22.0) / 2.0, w, 22.0);
        b.line(undo.x + 6.0, undo.y, undo.h, word, st);
        b.hit(undo, BrainAction::Shelf(super::shelf::ShelfAct::Undo));
    }
}

/// What the line is to a person.
pub(crate) fn spec(app: &BrainApp, a: &NoteAct) -> nova_app::access::Spec {
    use nova_app::access::{Role, Spec};
    match a {
        NoteAct::Trouble => Spec::called(Role::Label, app.status.clone().unwrap_or_default()),
        NoteAct::Card => Spec::called(Role::Label, app.note().unwrap_or_default()),
        NoteAct::Dismiss => Spec::called(Role::Button, crate::words::access::dismiss_note()),
        NoteAct::Gone => Spec::called(Role::Label, super::gone::said(app).unwrap_or_default()),
        NoteAct::OtherFolder => Spec::called(Role::Button, crate::words::folder::other_folder()),
        NoteAct::HomeFolder => Spec::called(Role::Button, crate::words::ui::home_folder()),
    }
}

/// Do it.
pub(crate) fn act(app: &mut BrainApp, a: NoteAct) {
    match a {
        NoteAct::Dismiss => app.dismiss_note(),
        NoteAct::HomeFolder => app.move_chat(nova_paths::xdg::home().to_string_lossy().into_owned()),
        // The chooser is the window's (`window::choose`).
        NoteAct::Trouble | NoteAct::Card | NoteAct::Gone | NoteAct::OtherFolder => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::DraftView;
    use crate::select::Selection;
    use crate::ui::{brain_body, FieldSpots, Marks};
    use nova_brain::{Autonomy, NewChat, Provider, Role, SessionInfo, State};
    use nova_paint::{Prim, TextStyle};
    use nova_theme::{Mode, Theme};
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// A narrow window: the note takes more than a line.
    fn body(a: &mut BrainApp) -> crate::ui::Body {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(), drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        brain_body(a, marks, (760.0, 700.0), &theme, Mode::Light, true, &mut Mono)
    }

    fn texts(prims: &[Prim]) -> Vec<(String, nova_theme::Color)> {
        prims.iter().filter_map(|p| if let Prim::Text { text, style, .. } = p { Some((text.clone(), style.color)) } else { None }).collect()
    }

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-note.sock".into(), chat, Arc::new(|| {}));
        a.sessions = vec![SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id: 3, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: "Подсчёт файлов в папке".into(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat,
            parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }];
        a
    }

    #[test]
    fn an_archived_chat_is_a_quiet_note_shown_whole_with_its_close() {
        let mut a = app();
        a.close(3);
        let note = a.note().unwrap_or_default().to_string();
        let b = body(&mut a);
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let shown = texts(&b.prims);
        let lines: Vec<&(String, nova_theme::Color)> = shown.iter().filter(|(t, _)| note.contains(t.as_str()) && t.len() > 8).collect();
        assert!(lines.len() >= 2, "wrapped, not cut with «…»: {shown:?}");
        assert!(!lines.iter().any(|(t, _)| t.ends_with('…')), "{lines:?}");
        assert!(lines.iter().all(|(_, c)| *c != theme.accent.danger), "no trouble: not red");
        let joined = lines.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(joined, note, "every word of it");
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Note(NoteAct::Dismiss)));
        assert_eq!(spec(&a, &NoteAct::Card).name.as_deref(), Some(note.as_str()), "the tree has it whole");
        act(&mut a, NoteAct::Dismiss);
        let b = body(&mut a);
        assert!(!b.hits.iter().any(|h| matches!(h.action, BrainAction::Note(_))));
    }

    #[test]
    fn trouble_stays_the_red_line_and_is_in_the_tree() {
        let mut a = app();
        a.close(3);
        a.status = Some("Служба помощника не отвечает".into());
        let b = body(&mut a);
        assert!(b.hits.iter().any(|h| h.action == BrainAction::Note(NoteAct::Trouble)), "trouble first, the note after it");
        assert!(!b.hits.iter().any(|h| h.action == BrainAction::Note(NoteAct::Card)));
        assert_eq!(spec(&a, &NoteAct::Trouble).name.as_deref(), Some("Служба помощника не отвечает"));
    }
}
