// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panes on the right of the transcript, as Claude Code's: one under
//! another, each with its head (its title, ×) and a body of its own. A pane
//! is a [`Pane`] — what it is called, its glyph in the title row, how it
//! draws and what its own clicks do — and a row of [`PANES`]: a new pane (a
//! terminal, the files, a preview) is a new module and a row there; the
//! window, the title row and the layout ([`nova_brain::layout`]) do not
//! change. Which are open is the model's (`BrainApp::layout`).

pub(crate) mod changes;
mod files;
mod pr;
pub(crate) mod preview;
pub(crate) mod repeat;
mod tasks;
pub(crate) mod terminal;

use crate::words::ui as w;
use super::{BrainAction, Part, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::layout::PaneId;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

/// A pane on the right.
pub(super) trait Pane: Sync {
    fn id(&self) -> PaneId;
    /// Its name on its button in the title row (and in its head, unless
    /// [`Self::label`] says more).
    fn title(&self) -> &'static str;
    /// What its head says now («main → sn/x» for «Изменения»).
    fn label(&self, app: &BrainApp) -> String {
        let _ = app;
        self.title().to_string()
    }
    /// Its glyph on the title row's button.
    fn icon(&self) -> Icon;
    /// It has a button in the title row; false: something else opens it
    /// («Настройки задачи» by the header's pencil).
    fn listed(&self) -> bool {
        true
    }
    /// Draw the body under the head into `r`; a click it handles itself is a
    /// [`BrainAction::Pane`] with this pane's id and a word of its own.
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure);
    /// Do what its own click said (`what`, as [`Self::draw`] gave it).
    fn act(&self, app: &mut BrainApp, what: &str) {
        let _ = (app, what);
    }
    /// Its scroll from the top, if its body scrolls: the wheel over a
    /// [`BrainAction::Pane`] of it moves this.
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        let _ = app;
        None
    }
    /// Draw its own head into `r` (left of the ×: tabs, buttons) instead
    /// of its label; false: it has none.
    fn head(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) -> bool {
        let _ = (b, app, r, m);
        false
    }
    /// What its own click `what` is called, for the accessibility tree.
    fn name(&self, app: &BrainApp, what: &str) -> String {
        let _ = app;
        format!("{}: {what}", self.title())
    }
    /// What its own click `what` is in the accessibility tree.
    fn own(&self, app: &BrainApp, what: &str) -> Own {
        let _ = (app, what);
        Own::Button
    }
    /// It takes the whole column, wider, alone («Развернуть»).
    fn wide(&self, app: &BrainApp) -> bool {
        let _ = app;
        false
    }
}

/// The panes there are, in the order of their buttons in the title row.
pub(super) static PANES: &[&dyn Pane] = &[&changes::Changes, &files::Files, &preview::Preview, &terminal::Terminal, &pr::Pr, &tasks::Tasks, &repeat::Settings];

/// The pane named `id`.
pub(super) fn pane(id: PaneId) -> Option<&'static dyn Pane> {
    PANES.iter().copied().find(|p| p.id() == id)
}

/// The name of the pane `id`, for the accessibility tree.
pub(crate) fn title(id: PaneId) -> &'static str {
    pane(id).map_or(w::pane(), |p| p.title())
}

/// What a pane's own click is called, for the accessibility tree.
pub(crate) fn name(app: &BrainApp, id: PaneId, what: &str) -> String {
    pane(id).map_or_else(|| what.to_string(), |p| p.name(app, what))
}

/// What a pane's own click is in the accessibility tree.
pub(crate) enum Own {
    Button,
    /// A switch, on or off.
    Switch(bool),
    /// Words to read: a press does nothing of its own.
    Text,
}

/// What a pane's own click is, for the accessibility tree.
pub(crate) fn own(app: &BrainApp, id: PaneId, what: &str) -> Own {
    pane(id).map_or(Own::Button, |p| p.own(app, what))
}

/// What a pane's own click does.
pub(crate) fn act(app: &mut BrainApp, id: PaneId, what: &str) {
    if let Some(p) = pane(id) {
        p.act(app, what);
    }
}

/// The scroll of the pane `id`, if it scrolls.
pub(crate) fn offset(app: &mut BrainApp, id: PaneId) -> Option<&mut f32> {
    pane(id)?.offset(app)
}

/// The head of a pane: its title and × that closes it.
pub(super) const HEAD: f32 = 44.0;

/// The open panes in the column `r`, one under another, equal heights.
pub(super) fn column(b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
    let hair = b.p.line;
    b.plate("pane-line", RectF::new(r.x, r.y, 1.0, r.h), PlateStyle::fill(0.0, hair, hair));
    let mut open: Vec<&dyn Pane> = app.layout.panes().iter().filter_map(|id| pane(*id)).collect();
    if let Some(wide) = open.iter().copied().find(|p| p.wide(app)) {
        open = vec![wide];
    }
    if open.is_empty() {
        return;
    }
    let h = r.h / open.len() as f32;
    for (i, p) in open.into_iter().enumerate() {
        let at = RectF::new(r.x + 1.0, r.y + i as f32 * h, r.w - 1.0, h);
        b.ids.item(Some(nova_paint::Ids::key(&p.id().0)));
        if i > 0 {
            b.plate("pane-sep", RectF::new(at.x, at.y, at.w, 1.0), PlateStyle::fill(0.0, hair, hair));
        }
        head(b, p, app, RectF::new(at.x, at.y, at.w, HEAD), m);
        p.draw(b, app, RectF::new(at.x, at.y + HEAD, at.w, at.h - HEAD), m);
    }
    b.ids.item(None);
}

/// How wide the column of panes is in `room` (the window right of the
/// sidebar): its own width, or most of the room for a pane drawn wide.
pub(super) fn width(app: &BrainApp, room: f32, normal: f32) -> f32 {
    let wide = app.layout.panes().iter().filter_map(|id| pane(*id)).any(|p| p.wide(app));
    let wanted = if wide { (room * 0.6).max(normal) } else { normal };
    wanted.min((room - nova_brain::layout::CHAT_LEAST).max(0.0))
}

fn head(b: &mut B, p: &dyn Pane, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
    if !p.head(b, app, RectF::new(r.x, r.y, r.w - 40.0, r.h), m) {
        let ts = b.ts(13.5, 600, b.text1());
        b.line(r.x + 16.0, r.y, r.h, m.ellipsize(&p.label(app), r.w - 64.0, &ts), ts);
    }
    let x = RectF::new(r.x + r.w - 36.0, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0);
    b.icon(RectF::new(x.x + 8.0, x.y + 8.0, 12.0, 12.0), Icon::Close, b.text2());
    b.hit(x, BrainAction::TogglePane(p.id()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_has_an_id_of_its_own() {
        let mut ids: Vec<&str> = PANES.iter().map(|p| p.id().0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PANES.len());
        assert!(PANES.iter().all(|p| pane(p.id()).is_some()));
    }
}
