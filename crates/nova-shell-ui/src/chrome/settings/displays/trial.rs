// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new mode on trial: «Оставить новый режим?» with the seconds left and
//! its buttons at the right, ringed in the accent — this waits for the
//! user. «Сравнить» flips to the other mode (Space), «Оставить» keeps the
//! one on screen (Enter), «Вернуть» goes back (Esc).

use super::*;

/// Draws the trial group at `y`; returns its bottom.
pub(super) fn draw(c: &mut Ctx, x: f32, y: f32, w: f32, left: u32, v: &DisplaysModel, m: &mut dyn Measure) -> f32 {
    let p = c.input.theme.palette(c.input.mode);
    let ring = [(0.0, 0.0, 3.0, p.ring_gap), (0.0, 0.0, 5.0, c.accent()[0])];
    let buttons = [
        (if v.trial_before { "Оставить этот" } else { "Оставить" }, Action::from(MonitorAction::Keep), Tint::Accent(c.accent()[1])),
        ("Сравнить", Action::from(MonitorAction::Flip), Tint::Clear),
        ("Вернуть", Action::from(MonitorAction::Revert), Tint::Clear),
    ];
    let widths: Vec<f32> = buttons.iter().map(|(label, ..)| c.button_width(Size::M, label, m)).collect();
    let room = widths.iter().sum::<f32>() + nova_paint::button::ROW_GAP * (buttons.len() - 1) as f32;
    let mut g = Group::new(c, "set-mon-trial", x, y, w).ringed(&ring);
    let (title, other) = if v.trial_before { ("Сейчас прежний режим", "к новому") } else { ("Оставить новый режим?", "с прежним") };
    let sub = format!("Без ответа вернётся прежний через {left} с");
    let placed = g.row(c, Row::new("set-mon-trial", title, &sub, Trail::Space(room, Size::M.height())).icon(Icon::Monitor, c.accent()), m);
    // Keeping is the main action, first.
    let mut bx = placed.control.x;
    for (i, ((label, action, tint), bw)) in buttons.into_iter().zip(widths).enumerate() {
        let rect = RectF::new(bx, placed.control.y, bw, Size::M.height());
        let (hovered, press) = c.touch(rect, &action);
        let button = nova_paint::Button::new(label, Size::M).tint(tint).hovered(hovered).pressed(press);
        let b = c.button(format!("set-mon-trial-btn-{i}"), bx, placed.control.y, button, m);
        c.hits.push(Hit { rect: b, action });
        bx += b.w + nova_paint::button::ROW_GAP;
    }
    if !v.trial_other.is_empty() {
        let line = format!("Пробел — сравнить {other}: {}", v.trial_other);
        g.row(c, Row::new("set-mon-compare", &line, "Каждое переключение — смена режима: экран может мигнуть на секунду-две", Trail::None), m);
    }
    g.end(c)
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn a_mode_on_trial_asks_to_keep_it_under_the_pictures() {
        let s = scene_of(model(Some(g8(Some(12), None))));
        let a = actions(&s);
        assert!(a.contains(&MonitorAction::Keep.into()) && a.contains(&MonitorAction::Revert.into()));
        assert!(has_text(&s, "через 12 с"));
        let keep = s.hits.iter().find(|h| h.action == MonitorAction::Keep.into()).unwrap().rect;
        let flip = s.hits.iter().find(|h| h.action == MonitorAction::Flip.into()).unwrap().rect;
        let revert = s.hits.iter().find(|h| h.action == MonitorAction::Revert.into()).unwrap().rect;
        assert!(keep.x + keep.w < flip.x && flip.x + flip.w < revert.x && keep.y == revert.y, "«Оставить», «Сравнить», «Вернуть», in a row");
        let card = plate(&s, "set-mon-trial").unwrap();
        assert!(keep.y > card.y && keep.y + keep.h < card.y + card.h && keep.x > card.x + card.w / 2.0, "the buttons sit at the right, in the group");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id == "set-mon-trial-sh1")), "ringed");
        let screens = plate(&s, "set-mon-screens").unwrap();
        let scales = plate(&s, "set-mon-scales").unwrap();
        assert!(screens.y + screens.h < card.y && card.y + card.h < scales.y, "between the pictures and the sizes: seen at once");
    }

    #[test]
    fn comparing_names_the_other_mode_and_warns_of_the_blink() {
        let mut v = g8(Some(9), None);
        v.trial_before = true;
        v.trial_other = "3840×2160, 120 Гц, 150 %".into();
        let s = scene_of(model(Some(v)));
        assert!(has_text(&s, "Сейчас прежний режим") && has_text(&s, "сравнить к новому: 3840×2160, 120 Гц, 150 %") && has_text(&s, "мигнуть"));
        assert!(has_text(&s, "Оставить этот"));
    }
}
