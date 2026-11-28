// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pairing under way, ringed in the accent — it waits for the user: what
//! to do on the device, its code in large digits, the answers. A device
//! that asked to pair itself (the computer was visible) is asked about.

use super::*;
use nova_system::{PairStep, Pairing};

/// The pairing card at `y`; returns its bottom.
pub(super) fn card(c: &mut Ctx, x: f32, y: f32, w: f32, p: &Pairing, m: &mut dyn Measure) -> f32 {
    let pal = c.input.theme.palette(c.input.mode);
    let ring = [(0.0, 0.0, 3.0, pal.ring_gap), (0.0, 0.0, 5.0, c.accent()[0])];
    let cancel = Action::System(SystemChange::Confirm(false));
    let accent = Tint::Accent(c.accent()[1]);
    let name = if p.name.is_empty() { "Устройство" } else { p.name.as_str() };
    let (title, sub, buttons): (String, String, Buttons) = match &p.step {
        PairStep::Waiting if p.address == p.name => {
            let sub = "Включите его и переведите в режим сопряжения: подключится, как найдётся";
            (format!("Ищем «{name}»…"), sub.into(), vec![(Tint::Clear, "Отменить", cancel)])
        }
        PairStep::Waiting => {
            let sub = "Устройство должно быть рядом и ждать сопряжения";
            (format!("Подключение к «{name}»…"), sub.into(), vec![(Tint::Clear, "Отменить", cancel)])
        }
        PairStep::Type { typed, .. } => {
            let sub = if *typed > 0 { format!("Набрано {typed} из 6, затем Enter") } else { "Наберите код на клавиатуре и нажмите Enter".into() };
            (format!("Код для «{name}»"), sub, vec![(Tint::Clear, "Отменить", cancel)])
        }
        PairStep::Confirm { code } => {
            let (title, sub) = match (p.incoming, code.is_empty()) {
                (true, true) => (format!("«{name}» хочет подключиться"), "Разрешить этому устройству сопряжение с компьютером?"),
                (true, false) => (format!("«{name}» хочет подключиться"), "Совпадает с кодом на устройстве? Если вы его не ждёте — отклоните"),
                (false, _) => (format!("Код для «{name}»"), "Совпадает с кодом на устройстве?"),
            };
            let no = if p.incoming { "Отклонить" } else { "Отменить" };
            (title, sub.into(), vec![(accent, "Подключить", Action::System(SystemChange::Confirm(true))), (Tint::Clear, no, cancel)])
        }
        PairStep::Failed { reason } => {
            let mut buttons = vec![(Tint::Clear, "Закрыть", cancel)];
            if !p.incoming {
                buttons.insert(0, (accent, "Повторить", Action::System(SystemChange::Pair { address: p.address.clone() })));
            }
            (format!("Не удалось подключить «{name}»"), reason.clone(), buttons)
        }
    };
    let size = Size::M;
    let room = buttons.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + button::ROW_GAP * (buttons.len() - 1) as f32;
    let mut g = Group::new(c, "set-bt-pair", x, y, w).ringed(&ring);
    let placed = g.row(c, Row::new("set-bt-pair", &title, &sub, Trail::Space(room, size.height())).icon(device_icon(p.kind), c.accent()), m);
    c.row_buttons("set-bt-pair-btn", &title, placed.control.x + placed.control.w, placed.control.y, size, &buttons, m);
    if let Some(code) = p.step.code().filter(|code| !code.is_empty()) {
        let typed = match p.step {
            PairStep::Type { typed, .. } => usize::from(typed),
            _ => 0,
        };
        let r = g.custom(c, CODE_H, 0.0);
        code_digits(c, r, code, typed, m);
    }
    g.end(c)
}

/// The height of the code's row.
const CODE_H: f32 = 72.0;

/// The code in large digits, centred, in threes; the digits typed so far in
/// the accent.
fn code_digits(c: &mut Ctx, r: RectF, code: &str, typed: usize, m: &mut dyn Measure) {
    const SIZE: f32 = 32.0;
    const GAP: f32 = 6.0;
    const SPLIT: f32 = 16.0;
    let style = |c: &Ctx, done: bool| TextStyle { mono: true, ..c.ts(SIZE, 600, if done { c.accent()[0] } else { c.text_color() }) };
    let digits: Vec<String> = code.chars().map(String::from).collect();
    let widths: Vec<f32> = digits.iter().map(|d| m.text_width(d, &style(c, false))).collect();
    let half = digits.len() / 2;
    let total = widths.iter().sum::<f32>() + GAP * digits.len().saturating_sub(1) as f32 + if half > 0 { SPLIT - GAP } else { 0.0 };
    let mut x = r.x + (r.w - total) / 2.0;
    let ty = r.y + (r.h - SIZE * 1.3) / 2.0;
    for (i, (d, dw)) in digits.into_iter().zip(widths).enumerate() {
        if i == half && i > 0 {
            x += SPLIT - GAP;
        }
        let st = style(c, i < typed);
        c.text((x, ty), d, st);
        x += dw + GAP;
    }
}
