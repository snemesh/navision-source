// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The size sheet: a slider from the smallest to the largest size with
//! both ends written under it, the size field, one line of what will
//! happen and why a direction is closed; before shrinking, a red question.

use super::{field, Col, FIELD_H, GAP};
use crate::sheet::resize::{Change, Resize};
use crate::sheet::FieldId;
use crate::ui::Act;
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{slider, Button, Icon, Slider, Tint};
use nova_theme::Color;

/// The footer with the main button dead while there is nothing to do.
fn footer(c: &mut Col, left: Option<(&str, Act)>, right: &[(&str, Act, Tint, bool)], m: &mut dyn Measure) {
    c.y += 2.0;
    if let Some((label, act)) = left {
        c.d.button(c.x, c.y, label, Size::L, None, Tint::Clear, act, m);
    }
    let widths: Vec<f32> = right.iter().map(|(l, ..)| Button::new(l, Size::L).width(m)).collect();
    let mut bx = c.x + c.w - widths.iter().sum::<f32>() - ROW_GAP * (right.len().max(1) - 1) as f32;
    for ((label, act, tint, live), w) in right.iter().zip(widths) {
        let dead = (!live).then(|| "Размер прежний: передвиньте ползунок или впишите новый.".to_string());
        c.d.button_or(bx, c.y, label, Size::L, None, *tint, act.clone(), dead, m);
        bx += w + ROW_GAP;
    }
    c.y += Size::L.height();
}

fn confirm(c: &mut Col, r: &Resize, m: &mut dyn Measure) {
    let red = [Color::hex(0xF28C9C), c.d.danger()];
    let new = r.size().map(nova_words::size).unwrap_or_default();
    c.header(Icon::Alert, red, &format!("Уменьшить «{}»?", r.name), &format!("{} → {new} · {}", nova_words::size(r.limits.current), r.fs), m);
    let unmount = if r.summary().contains("отмонтируется") { " На время том отмонтируется." } else { "" };
    c.para(&format!("Сначала сожмётся файловая система, затем раздел.{unmount} Сбой питания посреди уменьшения может испортить данные — важное сохраните заранее."), m);
    let danger = Tint::Accent(c.d.danger());
    footer(c, Some(("Назад", Act::SheetBack)), &[("Отмена", Act::SheetCancel, Tint::Clear, true), ("Уменьшить", Act::SheetNext, danger, true)], m);
}

pub(super) fn sheet(c: &mut Col, r: &Resize, m: &mut dyn Measure) {
    if r.confirming {
        return confirm(c, r, m);
    }
    let acc = c.d.acc;
    c.header(Icon::Resize, acc, "Изменить размер", &r.about, m);
    if let Some(why) = &r.refusal {
        c.para(why, m);
        footer(c, None, &[("Закрыть", Act::SheetCancel, Tint::Clear, true)], m);
        return;
    }
    let l = r.limits;
    // The slider, its tip over the knob while held.
    c.y += 4.0;
    let track = RectF::new(c.x + slider::KNOB / 2.0, c.y, c.w - slider::KNOB, slider::HEIGHT);
    let tip = r.size().map(nova_words::size);
    let s = Slider { value: r.value(), accent: acc, tip: tip.as_deref().filter(|_| r.held), disabled: !l.any() };
    let ground = c.d.ground();
    let (tc, knob) = (c.d.p.track, c.d.theme.chrome.knob);
    let id = format!("resize-{}", c.y);
    c.d.out.extend(s.prims(&id, track, &ground, tc, knob, m));
    if l.any() {
        // The knob overhangs the ends; a press a little off the track still lands.
        c.d.hit(RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0), Act::Slide(track));
    }
    c.y += slider::HEIGHT + 4.0;
    let ends = c.d.ts(12.0, 500, c.d.ink2());
    let (lo, hi) = (nova_words::size(l.min), nova_words::size(l.max));
    c.d.line(c.x, c.y, 16.0, lo, ends);
    let hw = m.text_width(&hi, &ends);
    c.d.line(c.x + c.w - hw, c.y, 16.0, hi, ends);
    c.y += 16.0 + GAP;
    c.label("Новый размер");
    let fr = RectF::new(c.x, c.y, c.w, FIELD_H);
    field(c.d, fr, FieldId::Size, &r.field, true, r.bad, false, "500 ГБ", m);
    c.y += FIELD_H + 8.0;
    let (text, color) = match r.change() {
        Change::Bad if r.bad => (r.summary(), c.d.danger()),
        Change::Shrink(_) => (r.summary(), c.d.ink()),
        _ => (r.summary(), c.d.ink2()),
    };
    c.hint(&text, color, m);
    let notes = r.notes();
    if !notes.is_empty() {
        c.y -= GAP - 4.0;
        let ink3 = c.d.ink3();
        c.hint(&notes.join(" "), ink3, m);
    }
    let (go, tint) = match r.change() {
        Change::Shrink(_) => ("Уменьшить…", Tint::Accent(c.d.danger())),
        _ => ("Изменить", Tint::Accent(acc[1])),
    };
    let live = !matches!(r.change(), Change::Same);
    footer(c, None, &[("Отмена", Act::SheetCancel, Tint::Clear, true), (go, Act::SheetNext, tint, live)], m);
}
