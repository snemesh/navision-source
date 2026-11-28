// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project page's card «При архиве чата»: the command run in a chat's
//! worktree when the chat goes to the archive (one line, as the name),
//! the switch «Удалять рабочее дерево, если все коммиты отправлены», and
//! a quiet word on what stays (`nova_agent::projects::Archive`; the
//! service does it, `nova-agentd`'s `hub::worktree::settle`).

use super::{ProjectAction, B};
use crate::ui::field::{field_of, FieldSpots, Shown, FIELD_H};
use crate::ui::BrainAction;
use crate::words::side as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::{Field, Form};
use nova_paint::Toggle;
use nova_theme::Color;

/// The switch's row.
const ROW: f32 = 36.0;
/// A line of the quiet word under it.
const LINE: f32 = 17.0;
const GAP: f32 = 6.0;

/// How tall the card's inside is at width `w`.
pub(super) fn height(b: &B, w: f32, m: &mut dyn Measure) -> f32 {
    FIELD_H + GAP + ROW + about_lines(b, w, m) as f32 * LINE + 2.0
}

fn about_lines(b: &B, w: f32, m: &mut dyn Measure) -> usize {
    let st = b.ts(12.0, 400, b.text2());
    nova_paint::wrap::ranges(w::on_archive_about(), w, &st, m).len()
}

/// The card's inside in `r`; `focused`: the window has the keyboard.
pub(super) fn draw(b: &mut B, spots: &mut FieldSpots, form: &Form, r: RectF, focused: bool, m: &mut dyn Measure) {
    let field = Field::OnArchive;
    let action = BrainAction::Project(ProjectAction::Field(field));
    let shown = Shown { key: field.into(), action, draft: &form.on_archive, shown: form.on_archive.text().to_string(), hint: field.hint() };
    field_of(b, spots, shown, RectF::new(r.x, r.y, r.w, FIELD_H), focused && form.focus == field, m);
    let row = RectF::new(r.x, r.y + FIELD_H + GAP, r.w, ROW);
    let (tw, th) = nova_paint::toggle::SIZE;
    b.hit(row, BrainAction::Project(ProjectAction::RemovePushed));
    let st = b.ts(13.0, 500, b.text1());
    b.line(row.x, row.y, ROW, m.ellipsize(w::remove_pushed(), row.w - tw - 12.0, &st), st);
    let (id, ground) = (b.id("pj-remove-pushed"), b.ground());
    let accent = b.theme.accent.chosen;
    b.out.extend(Toggle::new(form.remove_pushed).prims(&id, row.x + row.w - tw, row.y + (ROW - th) / 2.0, accent, Color::WHITE, &ground));
    let ss = b.ts(12.0, 400, b.text2());
    let mut y = row.y + ROW;
    for range in nova_paint::wrap::ranges(w::on_archive_about(), r.w, &ss, m) {
        b.line(r.x, y, LINE, w::on_archive_about()[range].trim(), ss);
        y += LINE;
    }
}
