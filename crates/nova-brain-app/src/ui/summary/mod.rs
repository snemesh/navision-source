// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Итог» of a chat: the header's button and the card it opens over the
//! top of the transcript — «✦ Итог», when it was made (or that it is being
//! made), «Обновить», «Скопировать» and ×; under them the body ([`body`]):
//! the lead, the sections and the verdict. The card is solid: the chat's
//! words under it do not show through.

mod body;

use super::{BrainAction, B};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle};

/// What the card's buttons and the header's do.
#[derive(Debug, Clone, PartialEq)]
pub enum SummaryAct {
    /// The header's «Итог» (and ⌘⇧I): the card shown or hidden.
    Toggle,
    Refresh,
    Copy,
    Close,
    /// A press on the card itself: nothing under it takes it.
    Card,
}

/// The head's row: ✦ Итог, when, the buttons.
const HEAD: f32 = 30.0;
const PAD: f32 = 16.0;
/// From the transcript's top to the card.
const TOP: f32 = 10.0;
/// Between the head and the body.
const UNDER_HEAD: f32 = 8.0;

/// The header's button at the left of `right`, if it fits past `left`;
/// returns where the next one ends.
pub(super) fn button(b: &mut B, app: &BrainApp, y: f32, left: f32, right: f32, m: &mut dyn Measure) -> f32 {
    let _ = app;
    let full = Button::new(w::summary(), Size::S).icon(Icon::Spark);
    let short = Button::new("", Size::S).icon(Icon::Spark);
    let Some(fits) = [full, short].into_iter().find(|c| right - c.width(m) >= left) else { return right };
    let x = right - fits.width(m);
    b.button("head-summary", x, y, fits, BrainAction::Summary(SummaryAct::Toggle), m);
    x - 8.0
}

/// The tooltip of the header's «Итог», where it was drawn among `hits`.
pub(super) fn tip(hits: &[super::BrainHit], action: &BrainAction) -> Option<(RectF, String)> {
    let at = hits.iter().rev().find(|h| *action == BrainAction::Summary(SummaryAct::Toggle) && h.action == *action)?.rect;
    Some((at, nova_app::keys::caption(w::summary_button()).into_owned()))
}

/// The card over the top of the transcript `view`, as wide as its column.
pub(super) fn card(b: &mut B, app: &BrainApp, view: RectF, m: &mut dyn Measure) {
    let Some(s) = app.shown_summary() else { return };
    let width = (view.w - 2.0 * super::g::PAD).min(super::g::MAX_TEXT);
    let x0 = view.x + (view.w - width) / 2.0;
    let inner = width - 2.0 * PAD;
    let (rows, verdict) = body::rows(b, s, inner, m);
    let foot = if verdict.is_some() { body::FOOT } else { 0.0 };
    let fixed = PAD + HEAD + UNDER_HEAD + foot + PAD;
    let most = (view.h - 2.0 * TOP).max(fixed + body::LINE);
    let (shown, cut) = body::fit(&rows, most - fixed);
    let h = fixed + body::height(shown).max(body::LINE) + if cut { body::LINE } else { 0.0 };
    let r = RectF::new(x0, view.y + TOP, width, h);
    b.drops("summary", r, 16.0, &[(0.0, 0.0, 1.0, b.p.hair_soft), (14.0, 32.0, -10.0, b.p.shadow)]);
    // Solid in both themes: the transcript's words must not show through.
    let fill = b.p.solid_window.with_alpha(1.0);
    b.plate("summary", r, PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(16.0, fill, fill) });
    b.hit(r, BrainAction::Summary(SummaryAct::Card));
    let (x, y) = (r.x + PAD, r.y + PAD - 6.0);
    head(b, s, x, y, r, m);
    let told = match &s.text {
        Some(Ok(text)) => text.clone(),
        _ => rows.iter().filter_map(|r| if let body::Row::Note(t, _) = r { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join(" "),
    };
    let top = y + HEAD + UNDER_HEAD;
    b.tell(RectF::new(x, top, inner, (r.y + r.h - top).max(body::LINE)), told);
    body::draw(b, shown, cut, x, top);
    if let Some(v) = &verdict {
        body::verdict(b, v, RectF::new(x, r.y + r.h - PAD - body::FOOT, inner, body::FOOT), m);
    }
}

/// The card's head at (`x`, `y`) in the card `r`: ✦ Итог, when it was made
/// (or that it is being made), and at the right «Обновить», copy and ×.
fn head(b: &mut B, s: &nova_brain::summary::Summary, x: f32, y: f32, r: RectF, m: &mut dyn Measure) {
    b.icon(RectF::new(x, y + (HEAD - 16.0) / 2.0, 16.0, 16.0), Icon::Spark, b.theme.accent.agent_from);
    let title = b.ts(14.0, 600, b.text1());
    b.line(x + 22.0, y, HEAD, w::summary(), title);
    let mut right = r.x + r.w - PAD + 4.0;
    let mut round = |b: &mut B, icon, act| {
        right -= 28.0;
        let at = RectF::new(right, y + (HEAD - 24.0) / 2.0, 24.0, 24.0);
        b.round("summary-button", at, nova_paint::Tint::Clear, false, BrainAction::Summary(act));
        b.icon(RectF::new(at.x + 5.0, at.y + 5.0, 14.0, 14.0), icon, b.text2());
    };
    round(b, Icon::Close, SummaryAct::Close);
    if matches!(s.text, Some(Ok(_))) {
        round(b, Icon::Copy, SummaryAct::Copy);
    }
    if !s.waiting() {
        let refresh = Button::new(w::summary_refresh(), Size::S).icon(Icon::Restart);
        right -= refresh.width(m) + 6.0;
        b.button("summary-refresh", right, y + (HEAD - Size::S.height()) / 2.0, refresh, BrainAction::Summary(SummaryAct::Refresh), m);
    }
    let meta = b.ts(12.0, 400, b.p.text_tertiary);
    let mx = x + 22.0 + m.text_width(w::summary(), &title) + 10.0;
    let when = if s.waiting() { w::summary_waiting().to_string() } else { s.made.map(made).unwrap_or_default() };
    if right - 8.0 - mx > 30.0 {
        b.line(mx, y, HEAD, m.ellipsize(&when, right - 8.0 - mx, &meta), meta);
    }
}

/// «в 14:32» today, «09.11 в 14:32» another day.
fn made(at: std::time::SystemTime) -> String {
    nova_time::local_of(at).map(|t| made_at(t, nova_time::today())).unwrap_or_default()
}

/// `t` on the wall clock as [`made`] says it on day `today`.
fn made_at(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    let time = w::summary_today(&format!("{}:{:02}", t.hour(), t.minute())).to_string();
    if t.date() == today {
        time
    } else {
        format!("{:02}.{:02} {time}", t.day(), t.month())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_summary_says_when_it_was_made() {
        let wall = |s: &str| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap();
        let today = wall("2026-11-09 12:00").date();
        nova_words::lang::with(nova_words::lang::Lang::Ru, || {
            assert_eq!(super::made_at(wall("2026-11-09 14:32"), today), "в 14:32");
            assert_eq!(super::made_at(wall("2026-11-09 04:02"), today), "в 4:02");
            assert_eq!(super::made_at(wall("2026-11-08 14:32"), today), "08.11 в 14:32");
        });
    }
}
