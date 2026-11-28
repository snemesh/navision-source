// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shown chat's queue over the composer ([`nova_brain::queue`]): the
//! messages sent while the agent works that wait for its turn's end, a row
//! each — its words on one line, its files counted, and ✎ (into the
//! composer), «Отправить сейчас» (into the running turn, where the agent
//! takes that) and × at the right. Over them, what the queue does: goes
//! after the answer, waits since the agent was stopped («Продолжить»), or
//! is being edited (Enter keeps it, Esc leaves it). The card is the «/btw»
//! card's frost; nothing shows with nothing queued.

use super::{BrainAction, B};
use crate::words::queue as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle, Tint};

/// What the queue's buttons do, by the message's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueAct {
    Edit(u64),
    Now(u64),
    Remove(u64),
    Resume,
    /// The card under its rows: a click goes to the composer.
    Card,
    /// A message's row, under its buttons: a click edits it.
    Row(u64),
}

/// The most rows shown; the rest are counted under them.
const ROWS: usize = 5;
const ROW: f32 = 30.0;
const HEAD: f32 = 26.0;
const PAD: f32 = 10.0;
/// A row's round buttons.
const BUTTON: f32 = 24.0;
/// Between the card and what is under it.
const GAP: f32 = 8.0;

/// How tall the card is, margin included; nothing with nothing queued.
pub(super) fn height(app: &BrainApp) -> f32 {
    let (queued, _) = app.queued();
    if queued.is_empty() {
        return 0.0;
    }
    let more = usize::from(queued.len() > ROWS);
    PAD + HEAD + (queued.len().min(ROWS) + more) as f32 * ROW + PAD / 2.0 + GAP
}

/// What the card's head says the queue does: goes after the answer, waits
/// since the agent was stopped, or is being edited.
pub(crate) fn head(app: &BrainApp) -> &'static str {
    match (app.composer.follow.editing().is_some(), app.queued().1) {
        (true, _) => w::queue_editing(),
        (false, true) => w::queue_held(),
        (false, false) => w::queue_head(),
    }
}

/// The card at `r` (its height from [`height`]).
pub(super) fn card(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let (queued, held) = app.queued();
    if queued.is_empty() {
        return;
    }
    let r = RectF::new(r.x, r.y, r.w, r.h - GAP);
    b.frost("queue", r, 14.0);
    b.hit(r, BrainAction::Queue(QueueAct::Card));
    let (x, inner) = (r.x + PAD, r.w - 2.0 * PAD);
    let editing = app.composer.follow.editing();
    // The head: a clock and what the queue does; «Продолжить» when it waits.
    let mut y = r.y + PAD;
    b.icon(RectF::new(x + 2.0, y + (HEAD - 14.0) / 2.0, 14.0, 14.0), Icon::Clock, b.text2());
    let head = head(app);
    let mut room = inner - 24.0;
    if held && editing.is_none() {
        let ls = b.ts(12.5, 600, b.theme.accent.nova);
        let label = w::resume();
        let lw = m.text_width(label, &ls) + 20.0;
        let at = RectF::new(r.x + r.w - PAD - lw, y + 1.0, lw, HEAD - 2.0);
        b.round("queue-resume", at, Tint::Clear, false, BrainAction::Queue(QueueAct::Resume));
        b.line(at.x + 10.0, at.y, at.h, label, ls);
        room -= lw + 8.0;
    }
    let hs = b.ts(12.5, 600, b.text2());
    b.line(x + 24.0, y, HEAD, m.ellipsize(head, room, &hs), hs);
    y += HEAD;
    // Now steers into the running turn; at rest it just goes.
    let can_now = !app.working() || app.can_steer();
    for q in queued.iter().take(ROWS) {
        let row = RectF::new(r.x + 4.0, y, r.w - 8.0, ROW);
        if editing == Some(q.n) {
            let c = b.theme.accent.agent_from.with_alpha(if b.dark { 0.16 } else { 0.10 });
            b.plate(&format!("queue-edit-{}", q.n), row, PlateStyle::fill(9.0, c, c));
        }
        b.hit(row, BrainAction::Queue(QueueAct::Row(q.n)));
        let mut right = r.x + r.w - PAD + 4.0;
        let mut button = |b: &mut B, icon, act, tag: &str| {
            right -= BUTTON + 2.0;
            let at = RectF::new(right, y + (ROW - BUTTON) / 2.0, BUTTON, BUTTON);
            b.round(&format!("queue-{tag}-{}", q.n), at, Tint::Clear, false, BrainAction::Queue(act));
            b.icon(RectF::new(at.x + 5.0, at.y + 5.0, 14.0, 14.0), icon, b.text2());
        };
        button(b, Icon::Close, QueueAct::Remove(q.n), "remove");
        if can_now {
            button(b, Icon::ChevronUp, QueueAct::Now(q.n), "now");
        }
        button(b, Icon::Edit, QueueAct::Edit(q.n), "edit");
        let mut text_room = right - 8.0 - (x + 24.0);
        if !q.attachments.is_empty() {
            let fs = b.ts(12.0, 500, b.p.text_tertiary);
            let files = w::files(q.attachments.len());
            let fw = m.text_width(&files, &fs);
            text_room -= fw + 8.0;
            b.line(right - 8.0 - fw, y, ROW, files, fs);
        }
        // Its first line: the rest shows when it is edited.
        let first = nova_brain::said::words(&q.text).lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        let ts = b.ts(13.5, 400, b.text1());
        b.line(x + 24.0, y, ROW, m.ellipsize(first, text_room.max(20.0), &ts), ts);
        y += ROW;
    }
    if queued.len() > ROWS {
        let ms = b.ts(12.0, 400, b.p.text_tertiary);
        b.line(x + 24.0, y, ROW, w::more(queued.len() - ROWS), ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_grows_with_its_rows_up_to_five() {
        let card = |rows: usize| PAD + HEAD + rows as f32 * ROW + PAD / 2.0 + GAP;
        assert_eq!(card(1) + 4.0 * ROW, card(5));
        const { assert!(BUTTON < ROW, "a row's buttons fit in it") };
    }
}
