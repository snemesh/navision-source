// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chat's header in the title row, as Claude Code's: the Помощник's
//! spark (the focus gradient) and the chat's name with ⌄ (its menu, `chat_menu`) from the edge of
//! the transcript's column, and «Остановить · Esc» at its right while the
//! agent works (■ Esc in a narrow window). A dispatcher's header says whether it follows its tasks
//! with nobody listening («Следит за задачами») or rests («Отдыхает»): a
//! press switches. Talk off is not the dispatcher off. Left of it, «Автопилот» (`autopilot`): lit while the
//! dispatcher decides for the user. The account's limit is in the chips under the composer
//! (`limit`); the model, the folder and the autonomy are chips there too.
//! A task of the dispatcher has its schedule's chips (`panes::repeat::head`);
//! a chat has «Итог» left of them (`summary`).

use crate::words::ui as w;
use super::{BrainAction, B, VIOLET};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{BrainApp, Role};
use nova_paint::button::Size;
use nova_paint::{Button, Icon};
use nova_theme::Color;

/// The spark's circle.
const SPARK: f32 = 22.0;
/// From the column's edge to the spark, as the mockup's `.name`.
const LEAD: f32 = 20.0;
/// Between the spark and the name, the name and its ⌄.
const GAP: f32 = 8.0;
/// The least room the chat's name is shown in: two letters and «…».
const MIN_NAME: f32 = 32.0;
/// What the header's buttons leave the chat's name (or all of a shorter
/// one): a few words to tell the chat by, and its ⌄ to open its menu. The
/// chips go to their glyphs, then away, before the name gets less (#2173).
const NAME_KEPT: f32 = 120.0;
/// A dispatcher that follows its tasks with nobody listening, and one that rests.
pub use crate::words::ui::watches;
pub use crate::words::ui::rests;

/// The header in `r` (from the transcript column's left edge to the panes'
/// buttons): its spark, the chat's name and ⌄, and «Остановить». A name
/// with too little room there moves the spark and the name left, as far as
/// `least` (past the sessions' button): over the sidebar the title row is
/// empty (#2154).
pub(super) fn header(b: &mut B, app: &BrainApp, r: RectF, least: f32, m: &mut dyn Measure) {
    let info = app.current_info();
    let spark = RectF::new(r.x + LEAD, r.y + (r.h - SPARK) / 2.0, SPARK, SPARK);
    // The dispatcher is named as itself: the voice of NovaOS, not one more chat.
    let dispatcher = info.is_some_and(|s| s.role == Role::Dispatcher);
    let title = if dispatcher { nova_brain::words::chat::dispatcher().to_string() } else { nova_brain::title::shown(&app.title()) };
    let ts = b.ts(14.0, 500, b.text1());
    let chev = 12.0;
    let x = spark.x + SPARK + GAP;
    // The name and ⌄ keep [`NAME_KEPT`]; the empty row left of the column
    // (to `least`) counts, as the name moves there when it lacks room.
    let keep = x - (r.x - least).max(0.0) + m.text_width(&title, &ts).min(NAME_KEPT) + 0.5 + GAP + chev;
    let mut right = r.x + r.w - 8.0;
    if let Some(d) = info.filter(|s| s.role == Role::Dispatcher) {
        let (word, icon) = if d.rest { (rests(), Icon::Moon) } else { (watches(), Icon::Eye) };
        let watch = Button::new(word, Size::S).icon(icon);
        right -= watch.width(m);
        b.button("head-rest", right, r.y + (r.h - Size::S.height()) / 2.0, watch, BrainAction::Rest(!d.rest), m);
        right -= 8.0;
        // Whether it decides for the user («Автопилот», lit while on) or asks them.
        right = super::autopilot::button(b, d, r, right, m) - 8.0;
    }
    // A task of the dispatcher: its schedule, «Запустить сейчас», its settings.
    right = super::panes::repeat::head::chips(b, app, r, keep, right, m);
    // «Итог» of a chat (not of the dispatcher, nor of a cloud session's page).
    if info.is_some() && !dispatcher && app.cloud_shown().is_none() {
        right = super::summary::button(b, app, r.y + (r.h - Size::S.height()) / 2.0, keep, right, m);
    }
    // Snoozed: when it is back; a press offers the times and «Вернуть сейчас».
    if let Some((id, until)) = info.and_then(|s| Some((s.id, s.snoozed?))) {
        let line = super::snooze::back_line(until);
        let away = [Button::new(&line, Size::S).icon(Icon::Clock), Button::new("", Size::S).icon(Icon::Clock)];
        let fits = away.into_iter().find(|c| right - c.width(m) >= keep);
        if let Some(away) = fits {
            right -= away.width(m);
            b.button("head-snoozed", right, r.y + (r.h - Size::S.height()) / 2.0, away, BrainAction::Snooze(super::snooze::SnoozeAct::Menu(id)), m);
            right -= 8.0;
        }
    }
    if app.working() && app.current.is_some() {
        // A narrow window shortens «Остановить · Esc» to ■ Esc, and leaves
        // it out where even that would take the name's room: Esc still stops.
        let full = Button::new(w::stop_esc(), Size::S);
        let short = Button::new("Esc", Size::S).icon(Icon::Stop);
        if let Some(stop) = [full, short].into_iter().find(|s| right - s.width(m) >= keep) {
            right -= stop.width(m);
            b.button("head-stop", right, r.y + (r.h - Size::S.height()) / 2.0, stop, BrainAction::Interrupt, m);
            right -= 14.0;
        }
    }
    // What the name lacks, taken from the empty row left of the column; half
    // a pixel of slack, or rounding cuts its last letter.
    let lacks = m.text_width(&title, &ts) + 0.5 - (right - x - GAP - chev);
    let shift = lacks.min(r.x - least).max(0.0);
    let (spark, x) = (RectF { x: spark.x - shift, ..spark }, x - shift);
    // A cloud session's page: the cloud in its sky.
    let (sky, glyph) = if app.cloud_shown().is_some() { (super::cloud::page::SKY, Icon::Cloud) } else { (VIOLET, Icon::Spark) };
    b.gradient("head-spark", spark, sky);
    b.icon(RectF::new(spark.x + 5.0, spark.y + 5.0, 12.0, 12.0), glyph, Color::WHITE);
    // The name gets what «Остановить» leaves; with too little for a few
    // letters it goes, rather than run under the button.
    let room = right - x - GAP - chev;
    if room < MIN_NAME || super::chat_menu::name_field(b, app, x, right - x, r, m) {
        return;
    }
    let name = m.ellipsize(&title, room, &ts);
    let w = m.text_width(&name, &ts);
    // The name and ⌄ open the chat's menu, as Claude Code's.
    if let Some(id) = app.current {
        b.hit(RectF::new(x - 6.0, r.y + 8.0, w + GAP + chev + 12.0, r.h - 16.0), BrainAction::Chat(super::chat_menu::ChatAct::Menu(id)));
    }
    b.line(x, r.y, r.h, name, ts);
    // A cloud session's page has no menu of a chat's.
    if app.cloud_shown().is_some() {
        return;
    }
    let c = b.p.text_tertiary;
    b.icon(RectF::new(x + w + GAP, r.y + (r.h - chev) / 2.0, chev, chev), Icon::ChevronDown, c);
}
