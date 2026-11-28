// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The commit's author, asked for where «Коммит» failed for want of one:
//! a card with the name and the e-mail (filled in from what git, the forge
//! and the agent's account know), where to write them — this repository or
//! every one (`~/.gitconfig`) — and «Сохранить и закоммитить». The model
//! is [`nova_brain::forge::author`]: nothing is written before the button.

use crate::words::forge as w;
use super::super::super::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use super::super::super::{BrainAction, B};
use super::ID;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::forge::author::{AuthorField, AuthorForm, Scope};
use nova_paint::button::Size;
use nova_paint::{Button, Tint};

const PAD: f32 = 12.0;
const HEAD: f32 = 28.0;
const LABEL: f32 = 18.0;
const GAP: f32 = 8.0;
const ROW: f32 = 40.0;
const NOTE: f32 = 20.0;

/// The words of the card's clicks, as [`super::Changes`]' `act` takes them.
pub(super) fn fields() -> [(AuthorField, &'static str, &'static str, &'static str); 2] {
    [
    (AuthorField::Name, "author-name", w::name(), w::name_hint()),
    (AuthorField::Email, "author-email", w::email(), w::email_hint()),
    ]
}
fn scopes() -> [(Scope, &'static str, &'static str); 2] {
    [(Scope::Repo, "author-repo", w::this_repo()), (Scope::Global, "author-global", w::all_repos())]
}

/// How tall the card is.
pub(super) fn height(form: &AuthorForm) -> f32 {
    let notes = usize::from(form.error.is_some()) + 1;
    HEAD + 2.0 * (LABEL + FIELD_H + GAP) + ROW + notes as f32 * NOTE + ROW + PAD
}

/// The card in `c`.
pub(super) fn card(b: &mut B, form: &AuthorForm, busy: bool, c: RectF, m: &mut dyn Measure) {
    b.frost("forge-author", c, 12.0);
    let head = b.ts(11.5, 600, b.text2());
    b.line(c.x + PAD, c.y + 4.0, 24.0, m.ellipsize(w::author_head(), c.w - 2.0 * PAD, &head), head);
    let (x, w) = (c.x + PAD, c.w - 2.0 * PAD);
    let mut y = c.y + HEAD;
    let label = b.ts(12.0, 500, b.text2());
    // The spots are the pane's only for this frame: a click focuses the
    // field and puts the caret at its end.
    let mut spots = FieldSpots::default();
    for (field, what, name, hint) in fields() {
        b.line(x, y, LABEL, name, label);
        y += LABEL;
        let shown = Shown { key: FieldKey::Author(field), action: BrainAction::Pane(ID, what.into()), draft: form.field(field), shown: form.field(field).text().to_string(), hint };
        field_of(b, &mut spots, shown, RectF::new(x, y, w, FIELD_H), form.typing && form.focus == field, m);
        y += FIELD_H + GAP;
    }
    // Where to write: a pair of buttons, the chosen one lit.
    let mut bx = x;
    for (scope, what, name) in scopes() {
        let mut button = Button::new(name, Size::S);
        if form.scope == scope {
            button = button.tint(Tint::Accent(b.theme.accent.chosen[1]));
        }
        bx += b.button(&format!("forge-{what}"), bx, y + (ROW - Size::S.height()) / 2.0, button, BrainAction::Pane(ID, what.into()), m) + 8.0;
    }
    y += ROW;
    let note = match form.scope {
        Scope::Repo => w::to_repo_config().to_string(),
        Scope::Global => w::to_global_config().to_string(),
    };
    let note = match &form.source {
        Some(from) => w::filled_in(from, &note),
        None => note,
    };
    let quiet = b.ts(12.0, 400, b.text2());
    if let Some(why) = form.error {
        let st = b.ts(12.5, 500, b.theme.accent.danger);
        b.line(x, y, NOTE, why, st);
        y += NOTE;
    }
    b.line(x, y, NOTE, m.ellipsize(&note, w, &quiet), quiet);
    y += NOTE;
    let by = y + (ROW - Size::S.height()) / 2.0;
    let save = Button::new(w::save_commit(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
    let sw = b.button("forge-author-save", x, by, save, BrainAction::Pane(ID, "author-save".into()), m);
    b.button("forge-author-cancel", x + sw + 8.0, by, Button::new(w::cancel(), Size::S), BrainAction::Pane(ID, "author-cancel".into()), m);
}
