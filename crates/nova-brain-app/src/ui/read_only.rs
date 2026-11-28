// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Over the composer when the shown chat is a CLI's session whose folder is
//! gone, opened only to be read ([`nova_brain::BrainApp::read_only`]): the
//! note says so, and «Новый чат» starts a new one in the chosen place.
//! Nothing typed goes to it: the service starts no agent there.

use super::{BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle, Tint};

const NOTE: f32 = 40.0;

/// How tall the note is (with its margin): nothing unless the shown chat is only read.
pub(super) fn height(app: &BrainApp) -> f32 {
    if app.read_only() { NOTE + 8.0 } else { 0.0 }
}

/// The note at `r` (its height from [`height`], margin included).
pub(super) fn note(b: &mut B, r: RectF, m: &mut dyn Measure) {
    let r = RectF::new(r.x, r.y, r.w, r.h - 8.0);
    b.frost("read-only-note", r, 16.0);
    let cy = r.y + r.h / 2.0;
    let quiet = b.p.text_tertiary;
    b.plate("read-only-dot", RectF::new(r.x + 14.0, cy - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, quiet, quiet));
    let new = Button::new(w::read_only_new(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let right = r.x + r.w - 10.0 - new.width(m);
    b.button("read-only-new", right, cy - Size::S.height() / 2.0, new, BrainAction::NewChat, m);
    let st = b.ts(12.5, 500, b.text1());
    let text = w::read_only_note();
    b.line(r.x + 30.0, r.y, r.h, m.ellipsize(text, right - 12.0 - (r.x + 30.0), &st), st);
}

#[cfg(test)]
mod tests {
    use crate::select::Selection;
    use crate::draft::DraftView;
    use crate::ui::{brain_body, BrainAction, FieldSpots, Marks};
    use nova_app::Measure;
    use nova_brain::{Autonomy, BrainApp, NewChat, Provider};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn shown(read_only: bool) -> (Vec<String>, bool) {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-read-only.sock".into(), chat, Arc::new(|| {}));
        let mut s: nova_brain::SessionInfo = serde_json::from_value(serde_json::json!({ "id": 3, "provider": "claude", "cwd": "/", "state": "idle" })).unwrap();
        s.past_only = read_only;
        a.sessions = vec![s];
        a.current = Some(3);
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let (mut sel, mut draft, mut spots) = (Selection::default(), DraftView::default(), FieldSpots::default());
        let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut crate::ui::TranscriptRows::default(), drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.5, tip: None, strip: None, keyed: None, read: Default::default() };
        let b = brain_body(&mut a, marks, (1100.0, 700.0), &theme, Mode::Light, true, &mut Mono);
        let texts = b.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
        (texts, b.hits.iter().any(|h| h.action == BrainAction::NewChat))
    }

    #[test]
    fn a_session_only_read_says_so_over_the_composer_and_offers_a_new_chat() {
        let (texts, new_chat) = shown(true);
        assert!(texts.iter().any(|t| t.starts_with("Папки этой сессии больше нет")), "{texts:?}");
        assert!(new_chat, "«Новый чат» is there");
        let (texts, _) = shown(false);
        assert!(!texts.iter().any(|t| t.contains("Папки этой сессии")), "an ordinary chat has no note: {texts:?}");
    }
}
