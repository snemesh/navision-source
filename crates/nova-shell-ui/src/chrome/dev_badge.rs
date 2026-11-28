// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar's «dev» badge: NovaOS runs a build from the working folder,
//! whose code agents can change, not the installed release (`docs/ROOT.md`,
//! stage 3). A small pill of its own left of the tray (of the right pill
//! when the tray is empty) with the kit's `.badge.wait` in it; the pointer
//! on it shows what it means, a click says more (the compositor's toast).
//! It stays in the minimal bar: it is not decoration.

use super::top_bar::{line, Line};
use super::*;

/// Between the badge's pill and the next pill to its right.
const APART: f32 = 8.0;
/// Between the pill's edge and the badge.
const PAD: f32 = 5.0;
/// The kit's `.badge`: 10 px semibold, 2 px over and under, 8 beside.
const SIZE: f32 = 10.0;
const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 2.0;
/// What the badge says, and what the pointer on it shows.
pub(super) const LABEL: &str = "dev";
pub(super) const TIP: &str = "Сборка из рабочей папки, не установленная версия";

/// The badge's pill ending [`APART`] left of `edge`, when this is a build
/// from the working folder ([`ShellInput::dev_build`]) → the left edge of
/// what the bar has there now.
pub(super) fn badge(c: &mut Ctx, m: &mut dyn Measure, edge: f32) -> f32 {
    if !c.input.dev_build {
        return edge;
    }
    let Line { y, h, mid } = line(c);
    let warn = c.input.theme.accent.warning;
    let style = c.ts(SIZE, 600, warn);
    let text_w = m.text_width(LABEL, &style);
    let badge_h = SIZE * 1.3 + 2.0 * PAD_Y;
    let badge_w = text_w + 2.0 * PAD_X;
    let w = 2.0 * PAD + badge_w;
    let pill = RectF::new(edge - APART - w, y, w, h);
    c.glass_pane("bar-dev", pill, h / 2.0, &c.glass_drops());
    let hit = Hit { rect: pill, action: Action::DevBuild };
    let hovered = c.hovered(hit.rect, &hit.action);
    if hovered {
        c.hover_plate("bar-dev-hover", RectF::new(pill.x + PAD - 2.0, mid - 12.0, badge_w + 4.0, 24.0));
    }
    let r = RectF::new(pill.x + PAD, mid - badge_h / 2.0, badge_w, badge_h);
    c.plate("bar-dev-badge", r, PlateStyle::fill(badge_h / 2.0, warn.with_alpha(0.18), warn.with_alpha(0.18)));
    c.text((r.x + PAD_X, r.y + PAD_Y), LABEL, style);
    c.hits.push(hit);
    if hovered {
        tip(c, m, pill);
    }
    pill.x
}

/// What the badge means, under it: the dock's tip, right-aligned with the
/// pill so it stays on the screen.
fn tip(c: &mut Ctx, m: &mut dyn Measure, pill: RectF) {
    let style = c.ts(11.0, 500, c.text_color());
    let w = (m.text_width(TIP, &style) + 18.0).round();
    let h = 22.0;
    let z = c.input.zone;
    let x = (pill.x + pill.w - w).max(z.x + c.input.theme.shell.screen_inset).round();
    let tip = RectF::new(x, (pill.y + pill.h + 6.0).round(), w, h);
    let plate = if c.dark() { c.glass_strong(8.0) } else { c.chip(8.0) };
    c.raised("bar-dev-tip", tip, plate, &c.chip_drops());
    c.text((tip.x + 9.0, tip.y + (h - 11.0 * 1.3) / 2.0), TIP, style);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn dev(t: &Theme) -> ShellInput<'_> {
        ShellInput { dev_build: true, ..input(t, &[]) }
    }

    #[test]
    fn the_installed_release_wears_no_badge() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        assert!(plate(&s, "bar-dev").is_none() && !texts(&s).contains(&LABEL));
        assert!(!s.hits.iter().any(|h| h.action == Action::DevBuild));
    }

    #[test]
    fn a_build_from_the_working_folder_wears_it_left_of_the_right_pill() {
        let t = theme();
        let s = build(&dev(&t), &mut Mono);
        let (pill, right) = (plate(&s, "bar-dev").expect("the badge's pill"), plate(&s, "bar-right").unwrap());
        assert_eq!(pill.x + pill.w + APART, right.x);
        assert_eq!((pill.y, pill.h), (right.y, right.h), "a pill of the bar");
        let badge = plate(&s, "bar-dev-badge").unwrap();
        assert!(badge.x > pill.x && badge.x + badge.w < pill.x + pill.w && badge.h < pill.h);
        assert!(texts(&s).contains(&LABEL));
        assert_eq!(s.hit_test(badge.x + 2.0, badge.y + 2.0), Some(&Action::DevBuild));
        assert!(plate(&s, "bar-dev-tip").is_none(), "the tip waits for the pointer");
        assert_eq!(plate(&s, "bar-right"), plate(&build(&input(&t, &[]), &mut Mono), "bar-right"), "the right pill keeps its place");
    }

    #[test]
    fn it_sits_left_of_the_tray_when_there_is_one() {
        let t = theme();
        let tray = [TrayIcon { id: 1, icon: None, name: "Telegram".into() }];
        let s = build(&ShellInput { tray: &tray, ..dev(&t) }, &mut Mono);
        let (pill, tray) = (plate(&s, "bar-dev").unwrap(), plate(&s, "bar-tray").unwrap());
        assert_eq!(pill.x + pill.w + APART, tray.x);
    }

    #[test]
    fn the_pointer_on_it_shows_what_it_means() {
        let t = theme();
        let s = build(&dev(&t), &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == Action::DevBuild).unwrap().clone();
        assert!(highlights(&hit.action), "a new frame when the pointer comes");
        let lit = build(&ShellInput { hover: Some(&hit), ..dev(&t) }, &mut Mono);
        assert!(plate(&lit, "bar-dev-hover").is_some());
        let tip = plate(&lit, "bar-dev-tip").expect("the tip");
        assert!(texts(&lit).contains(&TIP));
        assert!(tip.y > hit.rect.y + hit.rect.h, "under the bar");
        assert!(tip.x + tip.w <= hit.rect.x + hit.rect.w + 0.5 && tip.x >= 0.0, "on the screen");
    }

    #[test]
    fn the_minimal_bar_keeps_it() {
        let t = theme();
        let s = build(&ShellInput { bar_away: Away::GONE, ..dev(&t) }, &mut Mono);
        let (pill, right) = (plate(&s, "bar-dev").expect("still there"), plate(&s, "bar-right").unwrap());
        assert_eq!(pill.x + pill.w + APART, right.x, "beside the narrowed right pill");
        assert!(s.hits.iter().any(|h| h.action == Action::DevBuild));
    }
}
