// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место» in place of the chat ([`nova_brain::reclaim`]): what
//! the chats and tasks left on the disk, a row per kind — how many, how
//! big, why they may go and the first names, with a switch that keeps the
//! kind out of the removal — then «Удалить выбранное · 820 ГБ», which asks
//! «Точно удалить?» before it removes, and under it what stays and why.

use super::{g, sudo::toggle, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::reclaim::{Busy, Group, Kind};
use nova_brain::words::reclaim as w;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint, Toggle};

/// A press on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReclaimAct {
    /// Open the page (`nova-brain --reclaim`, Settings → Помощник).
    Show,
    Close,
    /// «Проверить снова».
    Look,
    /// A kind's switch: in or out of the removal.
    Toggle(Kind),
    /// «Удалить выбранное», then «Точно удалить?».
    Remove,
}

const ROW: f32 = 62.0;
const WIDTH: f32 = 640.0;
/// A line of what stays.
const STAY: f32 = 18.0;

/// The page in `main`.
pub(super) fn page(b: &mut B, app: &BrainApp, main: RectF, m: &mut dyn Measure) {
    let page = app.reclaim();
    b.hit(main, BrainAction::Transcript);
    let w = (main.w - 2.0 * g::PAD).min(WIDTH);
    let x = main.x + (main.w - w) / 2.0;
    let mut y = main.y + 14.0;
    let again = Button::new(w::look_again(), Size::M).icon(Icon::Restart).disabled(page.busy.is_some());
    let done = Button::new(crate::words::pages::done(), Size::M);
    let buttons = vec![("rc-look", again, BrainAction::Reclaim(ReclaimAct::Look)), ("rc-done", done, BrainAction::Reclaim(ReclaimAct::Close))];
    y = super::page_head::head(b, w::title(), buttons, x, y, w, m);
    let ss = b.ts(12.5, 400, b.text2());
    for r in nova_paint::wrap::ranges(w::about(), w, &ss, m) {
        b.line(x, y, 18.0, w::about()[r].trim(), ss);
        y += 18.0;
    }
    y += 14.0;
    let bottom = main.y + main.h;
    let groups = page.groups();
    let st = b.ts(13.5, 400, b.text2());
    match page.busy {
        Some(Busy::Looking) if page.report.is_none() => {
            b.line(x, y, 22.0, w::looking(), st);
            return;
        }
        _ if page.report.is_some() && groups.is_empty() => {
            b.line(x, y, 22.0, w::nothing(), st);
            y += 32.0;
        }
        _ => {}
    }
    for group in &groups {
        if y + ROW + Size::L.height() + 20.0 > bottom {
            break;
        }
        row(b, group, !page.skipped.contains(&group.kind), RectF::new(x, y, w, ROW), m);
        y += ROW + 8.0;
    }
    if !groups.is_empty() {
        y += 6.0;
        let size = nova_words::size(page.chosen().1);
        let (label, color) = if page.confirm { (w::sure(&size), b.theme.accent.danger) } else { (w::remove(&size), b.theme.accent.chosen[1]) };
        let busy = page.busy.is_some();
        let remove = Button::new(&label, Size::L).icon(Icon::Trash).tint(Tint::Accent(color)).disabled(busy || page.chosen().0.is_empty());
        b.button("rc-remove", x, y, remove, BrainAction::Reclaim(ReclaimAct::Remove), m);
        y += Size::L.height() + 8.0;
    }
    let status = match page.busy {
        Some(Busy::Looking) => Some(w::looking().to_string()),
        Some(Busy::Removing) => Some(w::removing().to_string()),
        None => page.status.clone(),
    };
    if let Some(status) = status {
        let st = b.ts(12.5, 500, b.text2());
        b.line(x, y + 2.0, 20.0, m.ellipsize(&status, w, &st), st);
        y += 26.0;
    }
    stays(b, &page.spared(), RectF::new(x, y + 8.0, w, bottom - y - 8.0), m);
}

/// A kind: its icon, name and count, size, why and names, and its switch.
fn row(b: &mut B, group: &Group, on: bool, row: RectF, m: &mut dyn Measure) {
    b.frost("rc-row", row, 14.0);
    let icon = RectF::new(row.x + 14.0, row.y + (ROW - 18.0) / 2.0, 18.0, 18.0);
    b.icon(icon, kind_icon(group.kind), b.text2());
    let (tw, th) = nova_paint::toggle::SIZE;
    let tx = row.x + row.w - 14.0 - tw;
    let ty = row.y + (ROW - th) / 2.0;
    toggle(b, tx, ty, on);
    b.hit(Toggle::rect(tx, ty), BrainAction::Reclaim(ReclaimAct::Toggle(group.kind)));
    let size = if group.kind == Kind::Branch { String::new() } else { nova_words::size(group.bytes) };
    let zs = b.ts(14.0, 600, b.text1());
    let zw = m.text_width(&size, &zs);
    b.line(tx - 14.0 - zw, row.y + 10.0, 20.0, size, zs);
    let text_x = icon.x + icon.w + 12.0;
    let max = (tx - 28.0 - zw - text_x).max(40.0);
    let ns = b.ts(14.0, 600, b.text1());
    let title = format!("{} · {}", w::kind(group.kind), w::items(group.count));
    b.line(text_x, row.y + 10.0, 20.0, m.ellipsize(&title, max, &ns), ns);
    let more = if group.count > group.names.len() { ", …" } else { "" };
    let sub = format!("{} — {}{more}", group.why, group.names.join(", "));
    let ss = b.ts(12.0, 400, b.text2());
    b.line(text_x, row.y + 33.0, 18.0, m.ellipsize(&sub, tx - 14.0 - text_x, &ss), ss);
}

fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Worktree | Kind::Branch => Icon::Worktree,
        Kind::Target => Icon::Code,
        Kind::Sandbox => Icon::Monitor,
        Kind::Other => Icon::Folder,
    }
}

/// «Остаётся»: a line per thing kept, its kind's name first, as many as fit.
fn stays(b: &mut B, spared: &[Group], r: RectF, m: &mut dyn Measure) {
    if spared.is_empty() || r.h < 2.0 * STAY {
        return;
    }
    let hs = b.ts(13.0, 600, b.text1());
    b.line(r.x, r.y, 20.0, w::stays(), hs);
    let ss = b.ts(12.0, 400, b.text2());
    let mut y = r.y + 24.0;
    for group in spared {
        for name in &group.names {
            if y + STAY > r.y + r.h {
                return;
            }
            let line = format!("{} · {name}", w::kind(group.kind));
            b.line(r.x, y, STAY, m.ellipsize(&line, r.w, &ss), ss);
            y += STAY;
        }
        if group.count > group.names.len() && y + STAY <= r.y + r.h {
            b.line(r.x, y, STAY, format!("{} · … {}", w::kind(group.kind), w::items(group.count - group.names.len())), ss);
            y += STAY;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, marks, theme, Mono};
    use super::super::{brain_body, BrainAction, Body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
    use super::*;
    use nova_brain::reclaim::{Item, Report, Spared};

    #[test]
    fn the_page_shows_each_kind_with_its_switch_and_what_stays() {
        let (t, mut a) = (theme(), app());
        let found = vec![
            Item { id: "target:/p/a/target".into(), kind: Kind::Target, path: "/p/a/target".into(), branch: None, bytes: 9_000_000_000, why: "сборка Cargo".into() },
            Item { id: "worktree:/r/.nova/worktrees/s1#nova/s1".into(), kind: Kind::Worktree, path: "/r/.nova/worktrees/s1".into(), branch: Some("nova/s1".into()), bytes: 1000, why: "пусто".into() },
        ];
        let spared = vec![Spared { kind: Kind::Worktree, path: "/r/.nova/worktrees/s2".into(), branch: Some("nova/s2".into()), why: "1 файл с изменениями".into() }];
        a.show_reclaim(Report { found, spared, ..Default::default() });
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let Body { prims, hits, .. } = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 800.0), &t, Mode::Light, true, &mut Mono);
        let texts: Vec<&str> = prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"Сборки target/ · 1 штука") && texts.contains(&"9,00 ГБ"), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("Удалить выбранное · 9,00 ГБ")), "{texts:?}");
        assert!(texts.contains(&"Рабочие деревья закрытых задач · nova/s2 — 1 файл с изменениями"), "{texts:?}");
        for kind in [Kind::Target, Kind::Worktree] {
            assert!(hits.iter().any(|h| h.action == BrainAction::Reclaim(ReclaimAct::Toggle(kind))), "{kind:?}'s switch");
        }
        assert!(hits.iter().any(|h| h.action == BrainAction::Reclaim(ReclaimAct::Remove)));
    }
}
