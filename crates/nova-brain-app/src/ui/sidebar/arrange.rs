// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moving and archiving the sidebar's groups (`nova_brain::tree::arrange`):
//! the menu's «Переместить выше», «Переместить ниже» and «В архив» (a
//! folder's group also «Новая задача в проекте» and «Диспетчер проекта»,
//! its folder made a project on the press: `nova_brain::project::adopt`), the
//! folded «Архив · N» at the end with each archived group's head and its
//! «Вернуть», and, while a head is dragged, the line where it will go and
//! the head carried under the pointer. Archiving takes a project out of the
//! list with its chats and the CLIs' sessions in it; nothing is deleted
//! (2026-11-02: it was «Скрыть из списка», and владелец looked for an
//! archive, as in Claude Code and Codex). Where a dragged head
//! goes is [`drop_before`], the same for the drawing and the window.

use crate::words::side as w;
use super::{BrainAction, HEAD, TEXT};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::adopt::Then;
use nova_brain::tree::{Fold, Group, GroupId};
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

/// «Архив · N»: a quiet line, as «История».
pub(super) const HIDDEN: f32 = 30.0;
/// The gap above it.
pub(super) const HIDDEN_GAP: f32 = 10.0;

/// What a press does to a group, by its head's key (its title names it, #1133).
#[derive(Debug, Clone, PartialEq)]
pub enum GroupAction {
    /// The «⋯» of a group that is no project, or a right click on its head:
    /// its menu.
    Menu(GroupId),
    /// «Переместить выше».
    Up(GroupId),
    /// «Переместить ниже».
    Down(GroupId),
    /// «В архив».
    Hide(GroupId),
    /// «Вернуть» of an archived group.
    Show(GroupId),
    /// «Новая задача в проекте» or the «+» of a folder's group: its folder
    /// made a project, then a new task in it (`nova_brain::project::adopt`).
    NewTask(GroupId),
    /// «Диспетчер проекта» of a folder's group: made a project, its dispatcher shown.
    Dispatcher(GroupId),
}

/// The menu's items that move and hide `group`: no «выше» for the
/// first group shown, no «ниже» for the last.
pub(crate) fn items(app: &BrainApp, group: &GroupId) -> Vec<(Icon, &'static str, GroupAction)> {
    let all = app.all_groups(&super::clock());
    let arrange = &app.sidebar.arrange;
    let mut items = Vec::new();
    if arrange.can_step(&group.key, true, &all) {
        items.push((Icon::ChevronUp, w::move_up(), GroupAction::Up(group.clone())));
    }
    if arrange.can_step(&group.key, false, &all) {
        items.push((Icon::ChevronDown, w::move_down(), GroupAction::Down(group.clone())));
    }
    items.push((Icon::Download, w::archive(), GroupAction::Hide(group.clone())));
    items
}

/// The group a dragged head goes before, the pointer at `y`: the first of
/// `heads` (titles and where their heads end, top to bottom) whose head is
/// under or below the pointer; none: after the last. Let go over a head,
/// the group goes before it; over a group's chats, after that group.
pub(crate) fn drop_before(heads: &[(String, f32)], y: f32) -> Option<String> {
    heads.iter().find(|(_, end)| *end > y).map(|(t, _)| t.clone())
}

/// «Архив · N» in `r`: how many, an amber dot when a session in one of
/// them waits for the user, and the triangle that opens them.
pub(super) fn hidden(b: &mut B, count: usize, open: bool, waiting: bool, r: RectF, m: &mut dyn Measure) {
    let line = b.p.line;
    b.plate("side-hidden-line", RectF::new(r.x + 10.0, r.y - HIDDEN_GAP / 2.0, r.w - 20.0, 1.0), PlateStyle::fill(0.0, line, line));
    super::lit(b, "side-hidden-lit", r);
    let tint = b.p.text_tertiary;
    b.icon(RectF::new(r.x + 11.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), Icon::Download, tint);
    let st = b.ts(12.5, 500, tint);
    let label = w::archive_n(count);
    let w = m.text_width(&label, &st);
    b.line(r.x + TEXT, r.y, r.h, label, st);
    let icon = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    b.icon(RectF::new(r.x + TEXT + w + 6.0, r.y + (r.h - 9.0) / 2.0, 9.0, 9.0), icon, tint);
    if waiting {
        let warn = b.theme.accent.warning;
        b.plate("side-hidden-wait", RectF::new(r.x + r.w - 17.0, r.y + (r.h - 7.0) / 2.0, 7.0, 7.0), PlateStyle::fill(3.5, warn, warn));
    }
    b.hit(r, BrainAction::Fold(Fold::Hidden));
}

/// An archived group's head in `r`: its folder, its name, quieter than a
/// shown one, and «Вернуть» under the pointer (a press anywhere on it
/// brings it back).
pub(super) fn hidden_head(b: &mut B, head: &Group, r: RectF, m: &mut dyn Measure) {
    super::lit(b, "side-hidden-head-lit", r);
    let icon = super::kind_icon(super::kind(head));
    b.icon(RectF::new(r.x + 10.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), icon, b.p.text_tertiary);
    let shown = super::hovered(b, r);
    let ss = b.ts(12.0, 500, b.theme.accent.nova);
    let show = w::restore();
    let sw = if shown { m.text_width(show, &ss) } else { 0.0 };
    let st = b.ts(13.5, 500, b.text2());
    b.line(r.x + TEXT, r.y, r.h, m.ellipsize(&head.title, r.w - TEXT - sw - 18.0, &st), st);
    if shown {
        b.line(r.x + r.w - 10.0 - sw, r.y, r.h, show, ss);
    }
    b.hit(r, BrainAction::Group(GroupAction::Show(head.id())));
}

/// While `group` is dragged: its head carried at the pointer and the line
/// where it will go. `heads`: the shown heads, keys and rects; `end`:
/// where the last group ends.
pub(super) fn dragged(b: &mut B, group: &GroupId, heads: &[(String, RectF)], end: f32, list: RectF, m: &mut dyn Measure) {
    let Some((_, y)) = b.hover else { return };
    let ends: Vec<(String, f32)> = heads.iter().map(|(t, r)| (t.clone(), r.y + r.h)).collect();
    let before = drop_before(&ends, y);
    let at = match &before {
        Some(t) => heads.iter().find(|(h, _)| h == t).map_or(end, |(_, r)| r.y - 4.0),
        None => end + 2.0,
    };
    let c = b.theme.accent.nova;
    b.plate("side-drop", RectF::new(list.x + 8.0, at - 1.0, list.w - 12.0, 2.0), PlateStyle::fill(1.0, c, c));
    b.plate("side-drop-dot", RectF::new(list.x + 4.0, at - 4.0, 8.0, 8.0), PlateStyle::fill(4.0, c, c));
    // The head under the pointer, as a tile in the hand.
    let card = RectF::new(list.x + 16.0, (y - HEAD / 2.0).clamp(list.y, list.y + list.h - HEAD), list.w - 24.0, HEAD);
    let fill = b.p.solid_window.with_alpha(1.0);
    b.drops("side-carry", card, 8.0, &[(1.0, 0.0, 0.0, b.p.edge), (8.0, 20.0, -6.0, b.p.shadow)]);
    b.plate("side-carry", card, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(8.0, fill, fill) });
    b.icon(RectF::new(card.x + 10.0, card.y + (HEAD - 16.0) / 2.0, 16.0, 16.0), Icon::Folder, b.text2());
    let st = b.ts(13.5, 600, b.text1());
    b.line(card.x + TEXT, card.y, HEAD, m.ellipsize(&group.title, card.w - TEXT - 10.0, &st), st);
}

/// What a group action is to a person (the accessibility tree).
pub(crate) fn spec(a: &GroupAction) -> nova_app::access::Spec {
    use nova_app::access::{Role::*, Spec};
    match a {
        GroupAction::Menu(g) => Spec::called(Button, w::group_menu(&g.title)),
        GroupAction::Up(g) => Spec::called(MenuItem, w::move_named_up(&g.title)),
        GroupAction::Down(g) => Spec::called(MenuItem, w::move_named_down(&g.title)),
        GroupAction::Hide(g) => Spec::called(MenuItem, w::archive_named(&g.title)),
        GroupAction::Show(g) => Spec::called(Button, w::restore_named(&g.title)),
        GroupAction::NewTask(g) => Spec::called(Button, crate::words::transcript::new_in_named(&g.title)),
        GroupAction::Dispatcher(g) => Spec::called(MenuItem, w::dispatcher_named(&g.title)),
    }
}

/// Do a group action; `at`: where the pointer pressed (the menu opens there).
pub(crate) fn act(app: &mut BrainApp, a: GroupAction, at: (f32, f32)) {
    let clock = super::clock();
    app.projects.popup = None;
    match a {
        GroupAction::Menu(group) => app.projects.popup = Some(nova_brain::project::Popup::Group { group, at }),
        GroupAction::Up(group) => app.step_group(&group.key, true, &clock),
        GroupAction::Down(group) => app.step_group(&group.key, false, &clock),
        GroupAction::Hide(group) => app.hide_group(&group.key, true, &clock),
        GroupAction::Show(group) => app.hide_group(&group.key, false, &clock),
        GroupAction::NewTask(group) => app.adopt_group(&group, Then::NewTask, &clock),
        GroupAction::Dispatcher(group) => app.adopt_group(&group, Then::Dispatcher, &clock),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_head_goes_before_the_head_it_is_let_go_over() {
        // Heads end at 100, 200 and 300; each is 30 high.
        let heads = [("NovaOS".to_string(), 100.0), ("site".to_string(), 200.0), ("Система".to_string(), 300.0)];
        assert_eq!(drop_before(&heads, 40.0).as_deref(), Some("NovaOS"));
        assert_eq!(drop_before(&heads, 150.0).as_deref(), Some("site"), "over NovaOS's chats: after it");
        assert_eq!(drop_before(&heads, 285.0).as_deref(), Some("Система"), "over the head, its middle or below");
        assert_eq!(drop_before(&heads, 299.0).as_deref(), Some("Система"));
        assert_eq!(drop_before(&heads, 320.0), None, "over the last group's chats: the end");
    }
}
