// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Over the composer, before anything is sent: the chat's subscription is
//! signed out (its CLI says so, `claude auth status`), and «Войти», which
//! signs Claude Code in in a terminal (another CLI: Settings → Аккаунты).
//! Without it the first message would only come back «Not logged in».

use super::{BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle, Tint};

const NOTE: f32 = 40.0;

/// How tall the note is (with its margin): nothing while signed in.
pub(super) fn height(app: &BrainApp) -> f32 {
    if app.signed_out().is_some() { NOTE + 8.0 } else { 0.0 }
}

/// The note at `r` (its height from [`height`], margin included).
pub(super) fn note(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let Some(agent) = app.signed_out() else { return };
    let r = RectF::new(r.x, r.y, r.w, r.h - 8.0);
    b.frost("sign-in-note", r, 16.0);
    b.hit(r, BrainAction::Composer);
    let cy = r.y + r.h / 2.0;
    let d = b.theme.accent.danger;
    b.plate("sign-in-dot", RectF::new(r.x + 14.0, cy - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, d, d));
    let s = Button::new(w::sign_in(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let right = r.x + r.w - 10.0 - s.width(m);
    b.button("sign-in", right, cy - Size::S.height() / 2.0, s, BrainAction::SignIn(agent.provider), m);
    let st = b.ts(12.5, 500, b.text1());
    let text = w::signed_out_note(agent.label());
    b.line(r.x + 30.0, r.y, r.h, m.ellipsize(&text, right - 12.0 - (r.x + 30.0), &st), st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::Selection;
    use crate::draft::DraftView;
    use crate::ui::{brain_body, FieldSpots, Marks};
    use nova_agent::detect::Status;
    use nova_brain::{Autonomy, NewChat, Provider};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};
    use std::path::PathBuf;
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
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

    /// The window as Claude Code answered `claude auth status`.
    fn app(signed_in: bool) -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-sign-in.sock".into(), chat, Arc::new(|| {}));
        a.menu.agents.set_loader(Arc::new(move || vec![Status { provider: Provider::CLAUDE, program: Some(PathBuf::from("/bin/true")), signed_in, account: String::new(), error: None }]));
        a.recheck_sign_in();
        a.rest();
        assert!(!a.menu.agents.unknown(), "the agents answer");
        a
    }

    #[test]
    fn signed_out_the_composer_says_so_and_offers_to_sign_in() {
        let mut a = app(false);
        let b = body(&mut a);
        let shown = texts(&b.prims);
        assert!(shown.iter().any(|t| t.starts_with("Claude: не выполнен вход")), "{shown:?}");
        assert!(shown.iter().any(|t| t == "Claude · Нет входа"), "the chip, not «Подписка»: {shown:?}");
        assert!(b.hits.iter().any(|h| h.action == BrainAction::SignIn(Provider::CLAUDE)));
    }

    #[test]
    fn signed_in_nothing_is_over_the_composer() {
        let mut a = app(true);
        let b = body(&mut a);
        let shown = texts(&b.prims);
        assert!(!shown.iter().any(|t| t.contains("не выполнен вход")), "{shown:?}");
        assert!(shown.iter().any(|t| t == "Claude"), "{shown:?}");
        assert!(!b.hits.iter().any(|h| matches!(h.action, BrainAction::SignIn(_))));
    }
}
