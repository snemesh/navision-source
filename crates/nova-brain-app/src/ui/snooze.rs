// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отложить» as drawn ([`nova_brain::snooze`]): its menu beside the chat
//! menu's item it came from (that menu stays open), or under a button — «На 3 часа», «Сегодня в 18:00»,
//! «Завтра в 9:00», «В понедельник в 9:00», «Своё время…» — in the
//! look of a chat's menu; and «Своё время…»'s card there: «Отложить до…»,
//! the field, the line under it saying when the chat would come back (or
//! what the field takes), and «Отложить».

use super::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::snooze::{self, local_now};
use nova_brain::words::snooze as w;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

/// What a press does with «Отложить».
#[derive(Debug, Clone, PartialEq)]
pub enum SnoozeAct {
    /// Open the menu of chat `id`'s choices.
    Menu(u64),
    /// Away until this (Unix ms).
    Until(u64, i64),
    /// «Своё время…».
    Custom(u64),
    /// «Вернуть сейчас».
    Back(u64),
    /// The custom time's field: the caret goes there.
    Field,
    /// «Отложить» under the field.
    Save,
}

/// «Вернётся завтра в 9:00» for a chat away until `until` (Unix ms).
pub(crate) fn back_line(until: i64) -> String {
    w::back_at(&snooze::when(snooze::local(until), local_now()))
}

/// The custom card's width.
const W: f32 = 280.0;
const PAD: f32 = 12.0;

/// The menu's items for chat `id` as of `now`, owned: the menu borrows
/// their words. A `snoozed` chat's start with «Вернуть сейчас».
pub(super) fn items(id: u64, now: jiff::civil::DateTime, snoozed: bool) -> Vec<(Icon, String, BrainAction)> {
    let back = snoozed.then(|| (Icon::Undo, w::unsnooze().to_string(), BrainAction::Snooze(SnoozeAct::Back(id))));
    let times = snooze::choices(now).into_iter().map(|(label, at)| (Icon::Clock, label, BrainAction::Snooze(SnoozeAct::Until(id, snooze::to_ms(at)))));
    let mut out: Vec<(Icon, String, BrainAction)> = back.into_iter().chain(times).collect();
    out.push((Icon::Edit, w::snooze_custom().into(), BrainAction::Snooze(SnoozeAct::Custom(id))));
    out
}

/// The open «Отложить» menu, kept inside `body`.
pub(super) fn menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(Popup::Snooze { id, at, menu }) = app.projects.popup else { return };
    let snoozed = app.sessions.iter().any(|s| s.id == id && s.snoozed.is_some());
    let owned = items(id, local_now(), snoozed);
    let items: Vec<(Icon, &str, BrainAction)> = owned.iter().map(|(i, l, a)| (*i, l.as_str(), a.clone())).collect();
    let own = items.len() - 1;
    // Beside a chat's menu: its submenu, the menu's backdrop round both.
    let pop = super::project::Pop { sub: menu.is_some(), ..super::project::Pop::default() };
    super::project::pop_menu_as(b, body, at, items, own, pop, m);
}

/// «Своё время…»'s card, kept inside `body`.
pub(super) fn custom(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(c) = app.snoozing() else { return };
    let h = PAD + 22.0 + FIELD_H + 8.0 + 18.0 + 10.0 + Size::S.height() + PAD;
    let x = c.at.0.min(body.x + body.w - W - 8.0).max(body.x + 8.0);
    let y = c.at.1.min(body.y + body.h - h - 8.0).max(body.y + 8.0);
    let r = RectF::new(x, y, W, h);
    super::project::frame(b, r, body);
    let (ix, iw) = (r.x + PAD, r.w - 2.0 * PAD);
    let ts = b.ts(13.0, 600, b.text1());
    b.line(ix, r.y + PAD - 2.0, 22.0, w::custom_title(), ts);
    let fy = r.y + PAD + 22.0;
    let action = BrainAction::Snooze(SnoozeAct::Field);
    let shown = Shown { key: FieldKey::Snooze, action, draft: &c.draft, shown: c.draft.text().to_string(), hint: w::custom_hint() };
    field_of(b, &mut FieldSpots::default(), shown, RectF::new(ix, fy, iw, FIELD_H), true, m);
    let now = local_now();
    let typed = app.snooze_typed(now);
    let ly = fy + FIELD_H + 8.0;
    // An empty field shows what it takes; typed, when it would bring the chat back.
    if !c.draft.text().trim().is_empty() {
        let (line, ink) = match typed {
            Some(t) => (w::back_at(&snooze::when(t, now)), b.text2()),
            None if snooze::gone_by(c.draft.text(), now) => (w::custom_past().to_string(), b.theme.accent.warning),
            None => (w::custom_none().to_string(), b.theme.accent.warning),
        };
        let ls = b.ts(12.0, 400, ink);
        b.line(ix + 2.0, ly, 18.0, m.ellipsize(&line, iw, &ls), ls);
    }
    let go = Button::new(w::snooze(), Size::S);
    let go = if typed.is_some() { go.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { go };
    let gw = go.width(m);
    b.button("snooze-go", r.x + r.w - PAD - gw, ly + 18.0 + 10.0, go, BrainAction::Snooze(SnoozeAct::Save), m);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_ends_with_a_time_of_ones_own() {
        let now = jiff::civil::date(2026, 11, 6).at(10, 0, 0, 0);
        let items = items(7, now, false);
        assert_eq!(items.first().map(|i| i.1.as_str()), Some("На 3 часа"));
        assert_eq!(items.last().map(|i| (i.1.as_str(), &i.2)), Some(("Своё время…", &BrainAction::Snooze(SnoozeAct::Custom(7)))));
        assert!(items.iter().all(|i| matches!(i.2, BrainAction::Snooze(SnoozeAct::Until(7, _)) | BrainAction::Snooze(SnoozeAct::Custom(7)))));
        let away = super::items(7, now, true);
        assert_eq!(away.first().map(|i| (i.1.as_str(), &i.2)), Some(("Вернуть сейчас", &BrainAction::Snooze(SnoozeAct::Back(7)))), "a snoozed chat's: back first");
    }
}
