// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The limit of the account the chat runs on, as the last chip under the
//! composer (Claude Code keeps it there): a short bar of how much is used
//! and «21%» — calm while there is room, amber from [`WARN`], red from
//! [`FULL`]; none once its window has started over (`nova_brain::limits`).
//! Of several windows (the week, Fable's week; Codex's five hours) it shows
//! the fullest still counting. Whose limit, over what window and when it
//! starts over («Лимит подписки Claude (аккаунт developer.developer):
//! израсходовано 37% · окно: неделя · обнулится 15.11 в 18:00») is its tooltip
//! ([`tip`]); a press opens its menu with every window (`menu::limit`).

use crate::words::ui as w;
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{limits::short, AccountLimits, BrainApp, Limits};
use nova_paint::PlateStyle;

/// Used past this share of the limit, the bar turns amber…
pub(super) const WARN: f32 = 75.0;
/// …and past this one, red.
pub(super) const FULL: f32 = 90.0;
/// The bar, as the mockup's `.meter`.
const BAR: (f32, f32) = (36.0, 4.0);
/// Between the bar and the share, and inside the chip's ends.
const GAP: f32 = 6.0;
const PAD: f32 = 9.0;

/// The limits of an account and the window its chip shows.
#[derive(Clone, Copy)]
pub(super) struct Told<'a> {
    pub account: &'a AccountLimits,
    pub window: &'a Limits,
}

/// The account's limit now, if its fullest window still counts.
pub(super) fn current(app: &BrainApp) -> Option<Told<'_>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let account = app.limit(now)?;
    Some(Told { account, window: account.shown(now)? })
}

/// «37%» of the chip's window, for screen readers.
pub(crate) fn share_of(app: &BrainApp) -> Option<String> {
    current(app).map(share)
}

/// «37%».
fn share(told: Told) -> String {
    format!("{:.0}%", told.window.used_percent)
}

fn style(b: &B, told: Told) -> nova_paint::TextStyle {
    let p = told.window.used_percent;
    let color = match p {
        p if p >= FULL => b.theme.accent.danger,
        p if p >= WARN => b.theme.accent.warning,
        _ => b.text2(),
    };
    b.ts(13.0, if p >= WARN { 600 } else { 400 }, color)
}

/// How wide the chip is.
pub(super) fn width(b: &B, told: Told, m: &mut dyn Measure) -> f32 {
    PAD + BAR.0 + GAP + m.text_width(&share(told), &style(b, told)) + PAD
}

/// The chip ending at `right` on the row at `y`, `h` high, tinted while
/// its menu is `open`; returns where it is.
pub(super) fn chip(b: &mut B, told: Told, right: f32, y: f32, h: f32, open: bool, m: &mut dyn Measure) -> RectF {
    let r = RectF::new(right - width(b, told, m), y, width(b, told, m), h);
    if open {
        let tint = b.p.hover;
        b.plate("limit-open", r, PlateStyle::fill(8.0, tint, tint));
    }
    let st = style(b, told);
    let used = told.window.used_percent;
    let bar = RectF::new(r.x + PAD, y + (h - BAR.1) / 2.0, BAR.0, BAR.1);
    let track = b.p.track;
    b.plate("limit-track", bar, PlateStyle::fill(BAR.1 / 2.0, track, track));
    let part = used.clamp(0.0, 100.0) / 100.0;
    if part > 0.0 {
        // The agent's colours while there is room, the warning's after.
        let (from, to) = if used >= WARN { (st.color, st.color) } else { (b.theme.accent.agent_from, b.theme.accent.agent_to) };
        let fill = RectF::new(bar.x, bar.y, (bar.w * part).max(BAR.1), bar.h);
        b.plate("limit-used", fill, PlateStyle { across: true, ..PlateStyle::fill(BAR.1 / 2.0, from, to) });
    }
    b.line(bar.x + bar.w + GAP, y, h, share(told), st);
    b.hit(r, BrainAction::ChipMenu(nova_brain::models::Chip::Limit));
    r
}

/// What the chip's tooltip says: whose limit, how much is used over which
/// window and when it starts over, said at `now` (unix ms) with the local
/// clock `offset_s` seconds from UTC.
pub(super) fn tip(told: Told, now: i64, offset_s: i64) -> String {
    let l = told.window;
    let (provider, percent, window) = (told.account.provider.label(), format!("{:.0}", l.used_percent), window_label(&l.window));
    let used = match short(&told.account.account) {
        "" => w::limit(provider, &percent, &window),
        who => w::who_limit(provider, who, &percent, &window),
    };
    match l.resets_at.filter(|&at| at > 0) {
        Some(at) => format!("{used} · {}", w::limit_resets(&nova_brain::resume::moment(at, now, offset_s))),
        None => used,
    }
}

/// The window as the tooltip says it, after «окно:»: its name in lower
/// case — «неделя», «неделя · Fable», Codex's «5 часов».
fn window_label(w: &str) -> String {
    let name = nova_brain::words::limits::window(w);
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::Provider;

    #[test]
    fn windows_read_as_hours_and_days() {
        assert_eq!(window_label("seven_day"), "неделя");
        assert_eq!(window_label("seven_day:Fable"), "неделя · Fable", "a model's week is named, not «seven day:Fable»");
        assert_eq!(window_label("seven_day_opus"), "неделя · Opus");
        assert_eq!(window_label("10080m"), "неделя");
        assert_eq!(window_label("300m"), "5 часов");
        assert_eq!(window_label("2880m"), "2 дн.");
        assert_eq!(window_label("90m"), "90 мин");
    }

    #[test]
    fn the_tip_names_whose_limit_its_window_and_when_it_starts_over() {
        // 2027-01-15 08:00 UTC; the local clock is three hours ahead.
        let now = 1_800_000_000_000 - 1_800_000_000_000 % 86_400_000 + 8 * 3_600_000;
        let soon = Some(now / 1000 + 7 * 3600 + 40 * 60);
        let later = Some(now / 1000 + 3 * 86_400);
        let window = |resets_at| Limits { used_percent: 63.4, resets_at, window: "seven_day".into() };
        let (me, nobody) = (AccountLimits::new(Provider::CLAUDE, "max · me@x.org".into()), AccountLimits::new(Provider::CLAUDE, String::new()));
        let (w_soon, w_none, w_later) = (window(soon), window(None), window(later));
        let told = |account, window| Told { account, window };
        assert_eq!(tip(told(&me, &w_soon), now, 3 * 3600), "Лимит подписки Claude (аккаунт me): израсходовано 63% · окно: неделя · обнулится в 18:40");
        assert_eq!(tip(told(&nobody, &w_none), now, 0), "Лимит подписки Claude: израсходовано 63% · окно: неделя", "the reset not known");
        assert!(tip(told(&nobody, &w_later), now, 0).ends_with("обнулится 18.01 в 08:00"), "another day: its date");
        assert_eq!(share(told(&nobody, &w_none)), "63%");
        let en = nova_words::lang::with(nova_words::lang::Lang::En, || tip(told(&me, &w_soon), now, 3 * 3600));
        assert_eq!(en, "Claude subscription limit (account me): 63% used · window: week · resets at 18:40");
    }
}
