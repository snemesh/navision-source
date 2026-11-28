// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The roles' card of the project page: a row per role — its name and what
//! it is for, then three pop-up buttons (agent, model, effort); «Охрана»'s
//! agent is its switch: «Только правила» or a reviewer — the note
//! under the subtasks, and the menu of the button that is open. What the
//! buttons show and offer is the model's (`nova_brain::project::roles`).

use crate::words::side as w;
use super::{ProjectAction, B};
use crate::ui::BrainAction;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::roles::{self, Choice, Slot};
use nova_brain::project::{Form, Role};
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

const ROW: f32 = 46.0;
/// A row per role.
const ROWS: f32 = Role::ALL.len() as f32;
const POP_H: f32 = 28.0;
/// Wide enough for «Как в Настройках» whole.
const POP_W: f32 = 156.0;
const GAP: f32 = 8.0;
const NOTE_LINE: f32 = 17.0;
const MENU_W: f32 = 230.0;
const MENU_ROW: f32 = 28.0;
/// The reason under a grey line's name.
const MENU_NOTE: f32 = 14.0;
const MENU_PAD: f32 = 6.0;

/// Where an open role's button was drawn, for its menu.
pub(super) type Anchor = Option<(Role, Slot, RectF)>;

/// The rows' height for width `w`, the note under them with it.
pub(super) fn height(b: &B, form: &Form, w: f32, m: &mut dyn Measure) -> f32 {
    let (note, _) = roles::subtasks_note(&form.roles);
    let st = b.ts(12.0, 400, b.p.text_tertiary);
    ROWS * ROW + 6.0 + nova_paint::wrap::ranges(&note, w, &st, m).len() as f32 * NOTE_LINE
}

/// The rows in `r` (the card's inside); returns where the open button is.
pub(super) fn rows(b: &mut B, app: &BrainApp, form: &Form, r: RectF, m: &mut dyn Measure) -> Anchor {
    let mut anchor = None;
    let pop_w = ((r.w - 150.0 - 2.0 * GAP) / 3.0).clamp(80.0, POP_W);
    for (i, role) in Role::ALL.into_iter().enumerate() {
        let y = r.y + i as f32 * ROW;
        if i > 0 {
            let c = b.p.line;
            b.plate("pj-role-line", RectF::new(r.x, y, r.w, 1.0), PlateStyle::fill(0.0, c, c));
        }
        let (name, about) = roles::about(role);
        let ns = b.ts(14.0, 600, b.text1());
        let qs = b.ts(12.0, 400, b.p.text_tertiary);
        let text_w = r.w - 3.0 * pop_w - 3.0 * GAP;
        b.line(r.x, y + 5.0, 20.0, m.ellipsize(name, text_w, &ns), ns);
        let detail = match form.roles.of(role).and_then(|c| c.profile()) {
            Some(p) => w::on_profile(about, p),
            None => about.to_string(),
        };
        b.line(r.x, y + 24.0, 16.0, m.ellipsize(&detail, text_w, &qs), qs);
        let mut x = r.x + r.w - 3.0 * pop_w - 2.0 * GAP;
        for slot in Slot::ALL {
            let at = RectF::new(x, y + (ROW - POP_H) / 2.0, pop_w, POP_H);
            let (label, live) = roles::shown(form, role, slot, app.projects.agents.as_deref(), app.role_models(), &app.profiles.list);
            pop(b, at, &label, live, BrainAction::Project(ProjectAction::Open(role, slot)), m);
            if app.projects.popup == Some(nova_brain::project::Popup::Role(role, slot)) {
                anchor = Some((role, slot, at));
            }
            x += pop_w + GAP;
        }
    }
    let (note, warn) = roles::subtasks_note(&form.roles);
    let color = if warn { b.theme.accent.warning } else { b.p.text_tertiary };
    let st = b.ts(12.0, if warn { 500 } else { 400 }, color);
    let mut y = r.y + ROWS * ROW + 6.0;
    for range in nova_paint::wrap::ranges(&note, r.w, &st, m) {
        b.line(r.x, y, NOTE_LINE, note[range].trim().to_string(), st);
        y += NOTE_LINE;
    }
    anchor
}

/// A pop-up button: its choice and ⌄; a dead one (the choice is the
/// system's or the profile's) reads quieter and takes no press.
fn pop(b: &mut B, r: RectF, label: &str, live: bool, action: BrainAction, m: &mut dyn Measure) {
    b.raised("pj-pop", r, 8.0);
    let st = b.ts(13.0, 400, if live { b.text1() } else { b.p.text_tertiary });
    b.line(r.x + 10.0, r.y, r.h, m.ellipsize(label, r.w - 34.0, &st), st);
    b.icon(RectF::new(r.x + r.w - 20.0, r.y + (r.h - 10.0) / 2.0, 10.0, 10.0), Icon::ChevronDown, b.p.text_tertiary);
    if live {
        b.hit(r, action);
    }
}

/// The open button's menu under it (over it near the bottom), in `body`.
pub(super) fn menu(b: &mut B, app: &BrainApp, form: &Form, (role, slot, at): (Role, Slot, RectF), body: RectF, m: &mut dyn Measure) {
    let choices = roles::choices(form, role, slot, app.projects.agents.as_deref(), app.role_models(), &app.profiles.list);
    let quiet = match slot {
        Slot::Agent => w::checking_agents(),
        _ => crate::words::talk::reading_models(),
    };
    let w = MENU_W.max(at.w);
    let note_style = b.ts(11.5, 400, b.p.text_tertiary);
    let note_width = w - 2.0 * MENU_PAD - 20.0;
    let rows: Vec<_> = choices.into_iter().flatten().map(|choice| {
        let note = choice.off.as_deref().map_or_else(Vec::new, |why| {
            nova_paint::wrap::ranges(why, note_width, &note_style, m).into_iter().map(|r| why[r].trim_end().to_string()).collect()
        });
        let height = MENU_ROW + MENU_NOTE * note.len() as f32;
        (choice, note, height)
    }).collect();
    let h = 2.0 * MENU_PAD + rows.iter().map(|(_, _, h)| h).sum::<f32>().max(MENU_ROW);
    let x = at.x.min(body.x + body.w - w - 8.0).max(body.x + 8.0);
    let y = if at.y + at.h + 4.0 + h <= body.y + body.h - 8.0 { at.y + at.h + 4.0 } else { (at.y - 4.0 - h).max(body.y + 8.0) };
    let r = RectF::new(x, y, w, h);
    frame(b, r, body);
    let mut y = r.y + MENU_PAD;
    if rows.is_empty() {
        let st = b.ts(13.0, 400, b.text2());
        b.line(r.x + MENU_PAD + 10.0, y, MENU_ROW, m.ellipsize(quiet, r.w - 2.0 * MENU_PAD - 20.0, &st), st);
    }
    for (choice, note, height) in rows {
        let row = RectF::new(r.x + MENU_PAD, y, r.w - 2.0 * MENU_PAD, height);
        item(b, row, &choice, role, m);
        for (i, line) in note.into_iter().enumerate() {
            b.line(row.x + 10.0, row.y + MENU_ROW - 6.0 + i as f32 * MENU_NOTE, MENU_NOTE, line, note_style);
        }
        y += height;
    }
}

/// A menu's solid card over `body`: a press beside it closes it.
pub(in crate::ui) fn frame(b: &mut B, r: RectF, body: RectF) {
    b.hit(body, BrainAction::Project(ProjectAction::ClosePopup));
    card(b, r);
}

/// A menu's solid card alone: a submenu's, over its menu's backdrop.
pub(in crate::ui) fn card(b: &mut B, r: RectF) {
    let fill = b.p.solid_window.with_alpha(1.0);
    let drops = [(1.0, 0.0, 0.0, b.p.edge), (12.0, 28.0, -10.0, b.p.shadow)];
    b.drops("pj-menu", r, 12.0, &drops);
    let style = PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(12.0, fill, fill) };
    b.plate("pj-menu", r, style);
    b.hit(r, BrainAction::Project(ProjectAction::Popup));
}

fn item(b: &mut B, row: RectF, c: &Choice, role: Role, m: &mut dyn Measure) {
    if c.picked {
        let tint = b.p.hover;
        b.plate("pj-menu-picked", row, PlateStyle::fill(7.0, tint, tint));
        b.icon(RectF::new(row.x + row.w - 24.0, row.y + (row.h - 13.0) / 2.0, 13.0, 13.0), Icon::Check, b.theme.accent.nova);
    }
    if c.off.is_none() {
        let st = b.ts(13.5, if c.picked { 600 } else { 400 }, b.text1());
        b.line(row.x + 10.0, row.y, row.h, m.ellipsize(&c.label, row.w - 44.0, &st), st);
        b.hit(row, BrainAction::Project(ProjectAction::Pick(role, c.value.clone())));
        return;
    }
    // Listed, not chosen here: the name grey, the reason under it.
    let st = b.ts(13.5, 400, b.p.text_tertiary);
    b.line(row.x + 10.0, row.y, MENU_ROW, m.ellipsize(&c.label, row.w - 20.0, &st), st);
    if let Some(reason) = &c.off {
        b.tell(row, format!("{} · {reason}", c.label));
    }
}
