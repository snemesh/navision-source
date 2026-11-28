// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' own sessions in the sidebar (`nova_brain::history`): those
//! Claude Desktop lists among a project's chats, as Claude Code shows them;
//! the rest at the end of the group, set in as its chats, a quiet «История»
//! with how many in a pill that opens them, and a row per session — a tiny mark of
//! where it was started (a terminal, Claude Desktop, an editor), its
//! title, how long ago. A press continues it in a new chat; a session left
//! in a worktree of the Помощник has a bin that removes that worktree.
//! Under the pointer a «⋯» opens its menu, as a right click does
//! ([`crate::ui::shelf`]); one put away says «в архиве» for its time.

use crate::words::side as w;
use super::{BrainAction, LINE, TEXT};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::history::{Origin, Past, Pasts, Tree};
use nova_brain::tree::{Fold, Side};
use nova_brain::{BrainApp, Provider};
use nova_paint::Icon;

/// «История»: shorter than a row, it is a quiet word.
const PASTS: f32 = 28.0;
/// How far a side session's row is set in under the session that started
/// it, a step per level, as Claude Desktop sets it in.
const SIDE_INDENT: f32 = 16.0;

/// What a press in the history does.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryAction {
    /// Continue the `i`-th session of the list in a new chat.
    Resume(usize),
    /// Remove the worktree at this path that a closed session left.
    RemoveTree(String),
    /// «Рабочее дерево» under the composer: the next new chat in one, or not.
    Isolate,
}

/// The height of a history line.
pub(super) fn height(line: &Side) -> f32 {
    match line {
        Side::Pasts { .. } => PASTS,
        _ => LINE,
    }
}

/// Draw a history line in `r`.
pub(super) fn line(b: &mut B, app: &BrainApp, line: &Side, r: RectF, m: &mut dyn Measure) {
    match line {
        Side::Pasts { group, count, open } => pasts(b, group, *count, *open, r, m),
        Side::Past(i) => {
            if let Some(p) = app.pasts.list.get(*i) {
                b.ids.item(Some(nova_paint::Ids::key(&p.id)));
                // A side session Claude Desktop lists is set in under the one that started it, as there.
                let set_in = SIDE_INDENT * nova_brain::history::depth(app, *i) as f32;
                row(b, p, *i, app.shelf().hides(p), RectF::new(r.x + set_in, r.y, r.w - set_in, r.h), m);
            }
        }
        _ => {}
    }
}

fn pasts(b: &mut B, group: &nova_brain::tree::GroupId, count: usize, open: bool, r: RectF, m: &mut dyn Measure) {
    super::lit(b, "side-pasts-lit", r);
    let tint = b.p.text_tertiary;
    let x = r.x + TEXT;
    b.icon(RectF::new(x, r.y + (r.h - 13.0) / 2.0, 13.0, 13.0), Icon::Clock, tint);
    let st = b.ts(12.5, 400, tint);
    b.line(x + 20.0, r.y, r.h, w::history(), st);
    let icon = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    let caret = RectF::new(r.x + r.w - 10.0 - 9.0, r.y + (r.h - 9.0) / 2.0, 9.0, 9.0);
    b.icon(caret, icon, tint);
    // How many, in a pill before the triangle.
    let cs = b.ts(11.0, 500, b.text2());
    let label = count.to_string();
    let w = m.text_width(&label, &cs) + 14.0;
    let pill = RectF::new(caret.x - 8.0 - w, r.y + (r.h - 18.0) / 2.0, w, 18.0);
    let fill = b.p.line;
    b.plate("side-pasts-pill", pill, nova_paint::PlateStyle::fill(9.0, fill, fill));
    b.line(pill.x + 7.0, pill.y, pill.h, label, cs);
    b.hit(r, BrainAction::Fold(Fold::History(group.clone())));
}

/// Session `p`, `i`-th of the list, in `r`; `shelved`: it is put away
/// ([`crate::ui::shelf`]), shown by «Показать скрытые».
fn row(b: &mut B, p: &Past, i: usize, shelved: bool, r: RectF, m: &mut dyn Measure) {
    super::lit(b, "side-past-lit", r);
    b.hit(r, BrainAction::History(HistoryAction::Resume(i)));
    let quiet = b.p.text_tertiary;
    let x = r.x + TEXT;
    b.icon(RectF::new(x, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), mark(p), quiet);
    let mut right = r.x + r.w - 10.0;
    if let Some(tree) = Tree::of(std::path::Path::new(&p.cwd)) {
        let bin = RectF::new(right - 20.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
        b.icon(RectF::new(bin.x + 4.0, bin.y + 4.0, 12.0, 12.0), Icon::Trash, quiet);
        b.hit(bin, BrainAction::History(HistoryAction::RemoveTree(tree.path.to_string_lossy().into_owned())));
        right -= 24.0;
    }
    // Under the pointer its menu's «⋯» stands where its time is.
    if super::hovered(b, r) {
        let more = RectF::new(right - 20.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
        b.icon(RectF::new(more.x + 3.0, more.y + 3.0, 14.0, 14.0), Icon::More, b.text2());
        b.hit(more, BrainAction::Shelf(crate::ui::shelf::ShelfAct::Menu(p.id.clone())));
        right = more.x - 6.0;
    } else {
        let ago = if shelved { w::archived().to_string() } else { ago(super::clock().now_ms - p.updated) };
        let ts = b.ts(11.5, 400, quiet);
        let w = m.text_width(&ago, &ts);
        b.line(right - w, r.y, r.h, ago, ts);
        right -= w + 8.0;
    }
    let x = x + 20.0;
    // A session whose folder is gone only opens to be read: quieter, as a thing that does not go on.
    let st = b.ts(13.0, 400, if p.gone { quiet } else { b.text2() });
    let title = if p.title.trim().is_empty() { nova_brain::title::untitled().to_string() } else { nova_brain::title::shown(&p.title) };
    b.line(x, r.y, r.h, m.ellipsize(&title, right - x, &st), st);
}

/// Where it was started, as a tiny glyph: a terminal, Claude, an editor's
/// code; Codex's own app and everything else, the agent's spark.
fn mark(p: &Past) -> Icon {
    match (p.origin, p.provider) {
        (Origin::Terminal, _) => Icon::Terminal,
        (Origin::Editor, _) => Icon::Code,
        (Origin::Desktop, Provider::CLAUDE) => Icon::Agent,
        _ => Icon::Spark,
    }
}

/// How long ago, as briefly as a row has room for: «сейчас», «5 мин», «3 ч», «2 дн», «4 нед».
pub(crate) fn ago(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => w::now().into(),
        1..=59 => w::minutes(min),
        60..=1439 => w::hours(min / 60),
        1440..=20159 => w::days(min / 1440),
        _ => w::weeks(min / 10080),
    }
}

/// What a history action is to a person (the accessibility tree).
pub(crate) fn spec(pasts: &Pasts, a: &HistoryAction) -> nova_app::access::Spec {
    use nova_app::access::{Role::*, Spec};
    match a {
        HistoryAction::Resume(i) => {
            let p = pasts.list.get(*i);
            let title = p.map(|p| p.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| nova_brain::title::untitled().into());
            let from = p.map(|p| format!("{} {}", p.provider.label(), p.origin.label())).unwrap_or_default();
            let gone = p.is_some_and(|p| p.gone);
            Spec::called(ListItem, if gone { w::read_gone(&title, from.trim()) } else { w::resume(&title, from.trim()) })
        }
        HistoryAction::RemoveTree(path) => Spec::called(Button, w::remove_tree(path)),
        HistoryAction::Isolate => Spec::called(Switch, crate::words::ui::worktree()).checked(pasts.isolate),
    }
}

/// Do a history action.
pub(crate) fn act(app: &mut BrainApp, a: HistoryAction) {
    match a {
        HistoryAction::Resume(i) => app.continue_past(i),
        HistoryAction::RemoveTree(path) => app.remove_tree(path),
        HistoryAction::Isolate => app.toggle_isolate(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_brief() {
        assert_eq!(ago(-5), w::now());
        assert_eq!(ago(59_000), w::now());
        assert_eq!(ago(5 * 60_000), "5 мин");
        assert_eq!(ago(3 * 3_600_000), "3 ч");
        assert_eq!(ago(2 * 86_400_000), "2 дн");
        assert_eq!(ago(30 * 86_400_000), "4 нед");
    }
}
