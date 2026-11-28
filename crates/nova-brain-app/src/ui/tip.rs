// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tooltip: a few words on an opaque plate over the thing the pointer has
//! rested on (the window says when, `window/tip.rs`), kept inside the
//! window and wrapped to a short measure; and what the composer's ones say.

use crate::words::ui as w;
use super::{composer::Placed, limit, BrainAction, TalkAction, B};
use nova_brain::context::{share, tokens};
use nova_brain::{models::Chip, BrainApp};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::PlateStyle;

/// The widest a tooltip's lines go.
const MEASURE: f32 = 300.0;
const PAD: (f32, f32) = (12.0, 8.0);
const LINE: f32 = 17.0;
/// Between the tooltip and what it is about.
const OVER: f32 = 8.0;

/// `text` over `anchor`, inside `bounds`; under it when there is no room over it.
pub(super) fn tip(b: &mut B, anchor: RectF, text: &str, bounds: RectF, m: &mut dyn Measure) {
    let st = b.ts(12.5, 400, b.text1());
    let lines = nova_paint::wrap::ranges(text, MEASURE, &st, m);
    let w = lines.iter().map(|r| m.text_width(&text[r.clone()], &st)).fold(0.0, f32::max) + 2.0 * PAD.0;
    let h = lines.len() as f32 * LINE + 2.0 * PAD.1;
    let r = place(anchor, (w, h), bounds);
    // Opaque, as the chips' menus and the `/` list are: nothing under it shows through.
    let fill = b.p.solid_window.with_alpha(1.0);
    b.drops("tip", r, 12.0, &[(1.0, 0.0, 0.0, b.p.edge), (10.0, 24.0, -10.0, b.p.shadow)]);
    b.plate("tip", r, PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(12.0, fill, fill) });
    for (k, line) in lines.into_iter().enumerate() {
        b.line(r.x + PAD.0, r.y + PAD.1 + k as f32 * LINE, LINE, text[line].trim_end(), st);
    }
}

/// What the composer's region doing `action` says, and where it is.
pub(super) fn composer_tip(app: &BrainApp, action: &BrainAction, placed: &Placed) -> Option<(RectF, String)> {
    let said = |at: RectF, text: &str| Some((at, nova_app::keys::caption(text).into_owned()));
    // A chip of its glyph alone says its words.
    if let Some((at, _, words)) = placed.compact.iter().find(|(_, a, _)| a == action) {
        return said(*at, words);
    }
    match action {
        BrainAction::ChipMenu(Chip::Limit) => {
            let clock = super::sidebar::clock();
            Some((placed.limit?, limit::tip(limit::current(app)?, clock.now_ms, clock.offset_s)))
        }
        // How full the context is, in tokens, and what its menu offers.
        BrainAction::ChipMenu(Chip::Context) => {
            let c = app.context()?;
            let (percent, used, window) = (format!("{:.0}", share(&c)), tokens(c.used), tokens(c.window));
            said(placed.context, &w::tip_context(&percent, &used, &window, nova_brain::words::context::compact_now()))
        }
        BrainAction::Talk(TalkAction::Toggle) if app.talk.state.on() => said(placed.talk, w::tip_talk_end()),
        BrainAction::Talk(TalkAction::Toggle) => said(placed.talk, w::tip_talk()),
        BrainAction::Talk(TalkAction::MicOn) => said(placed.talk, w::tip_mic_on()),
        BrainAction::Send => said(placed.main, &send_tip(app)),
        BrainAction::Stop => said(placed.main, w::tip_stop()),
        // Which chip is the agent and which its model (#846).
        BrainAction::ChipMenu(Chip::Who) => said(placed.who, w::tip_who()),
        BrainAction::ModelMenu => said(placed.model, &super::menu::model_tip(app)),
        _ => None,
    }
}

/// What the send button does now: sends, keeps an edit, steers or queues.
pub(crate) fn send_tip(app: &BrainApp) -> String {
    use crate::words::queue as q;
    match (app.composer.follow.editing().is_some(), app.working(), app.follow(false)) {
        (true, _, _) => q::tip_save().into(),
        (false, false, _) => w::tip_send().into(),
        (false, true, nova_brain::queue::Follow::Queue) if !app.can_steer() => q::tip_queue_only().into(),
        (false, true, nova_brain::queue::Follow::Queue) => q::tip_queue().into(),
        (false, true, _) => q::tip_steer().into(),
    }
}

/// Where a tooltip of `size` goes: centred over `anchor`, else under it,
/// moved in to stay inside `bounds`.
fn place(anchor: RectF, (w, h): (f32, f32), bounds: RectF) -> RectF {
    let x = (anchor.x + anchor.w / 2.0 - w / 2.0).clamp(bounds.x + 8.0, (bounds.x + bounds.w - 8.0 - w).max(bounds.x + 8.0));
    let over = anchor.y - OVER - h;
    let y = if over >= bounds.y + 8.0 { over } else { anchor.y + anchor.h + OVER };
    RectF::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tip_stands_over_its_anchor_inside_the_window() {
        let bounds = RectF::new(0.0, 0.0, 800.0, 600.0);
        let r = place(RectF::new(300.0, 500.0, 100.0, 32.0), (200.0, 50.0), bounds);
        assert_eq!(r, RectF::new(250.0, 442.0, 200.0, 50.0));
        let left = place(RectF::new(0.0, 500.0, 40.0, 32.0), (200.0, 50.0), bounds);
        assert_eq!(left.x, 8.0, "moved in from the edge");
        let top = place(RectF::new(300.0, 20.0, 100.0, 32.0), (200.0, 50.0), bounds);
        assert_eq!(top.y, 60.0, "no room over it: under it");
    }
}
