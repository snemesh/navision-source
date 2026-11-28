// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rename sheet: «Метка файловой системы» with its limit counted as
//! the user types (or what is wrong, in red), «Имя раздела» on GPT, what a
//! new label does to a mounted volume, why the boot forbids it; for a
//! drive, its name in NovaOS. «Переименовать» is dead with the reason
//! while there is one.

use super::{field, Col, FIELD_H};
use crate::sheet::rename::{RenameSheet, Target};
use crate::sheet::FieldId;
use crate::ui::Act;
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::button::{Size, ROW_GAP};
use nova_paint::{Button, Icon, Tint};

/// A field of the sheet with its line under it.
fn row(c: &mut Col, r: &RenameSheet, id: FieldId, title: &str, hint: &str, line: (String, bool), m: &mut dyn Measure) {
    c.label(title);
    let rect = RectF::new(c.x, c.y, c.w, FIELD_H);
    field(c.d, rect, id, r.field(id), r.focus == id, r.bad == Some(id) || line.1, false, hint, m);
    c.y += FIELD_H + 6.0;
    let color = if line.1 { c.d.danger() } else { c.d.ink2() };
    c.hint(&line.0, color, m);
}

pub(super) fn sheet(c: &mut Col, r: &RenameSheet, m: &mut dyn Measure) {
    let acc = c.d.acc;
    let drive = matches!(r.target, Target::Drive { .. });
    c.header(Icon::Edit, acc, if drive { "Переименовать диск" } else { "Переименовать том" }, &r.about, m);
    if drive {
        row(c, r, FieldId::Name, "Имя диска", "Имя", r.label_line(), m);
    } else {
        if r.fs().is_some() {
            row(c, r, FieldId::Name, "Метка файловой системы", "Без метки", r.label_line(), m);
        }
        if r.part_name.is_some() {
            row(c, r, FieldId::PartName, "Имя раздела", "Без имени", r.part_line(), m);
        }
        if let Some(n) = r.notice() {
            let ink = c.d.ink();
            c.hint(&n, ink, m);
        }
    }
    let refusal = r.refusal();
    if let Some(why) = refusal.as_deref().filter(|w| !w.starts_with("Проверяю")) {
        let red = c.d.danger();
        c.hint(why, red, m);
    }
    // The footer, the main button dead with the reason.
    c.y += 2.0;
    let pri = Tint::Accent(acc[1]);
    let right = [("Отмена", Act::SheetCancel, Tint::Clear, None), ("Переименовать", Act::SheetNext, pri, refusal)];
    let widths: Vec<f32> = right.iter().map(|(l, ..)| Button::new(l, Size::L).width(m)).collect();
    let mut bx = c.x + c.w - widths.iter().sum::<f32>() - ROW_GAP;
    for ((label, act, tint, dead), w) in right.into_iter().zip(widths) {
        c.d.button_or(bx, c.y, label, Size::L, None, tint, act, dead, m);
        bx += w + ROW_GAP;
    }
    c.y += Size::L.height();
}
