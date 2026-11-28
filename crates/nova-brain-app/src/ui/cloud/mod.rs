// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's cloud sessions in the window ([`nova_brain::cloud`]): a
//! row under the sidebar's «Облако» — its title and how long ago it was
//! started, the agent's ring while it is still starting —, its page in
//! the transcript's place ([`page`]), the composer's one chip while the
//! next chat goes to the cloud or a session is shown, and what a press
//! on them does.

pub(crate) mod page;

use crate::ui::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::cloud::Task;
use nova_brain::words::cloud as w;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press on a cloud session does.
#[derive(Debug, Clone, PartialEq)]
pub enum CloudAction {
    /// Its row: show its page.
    Open(u64),
    /// «Открыть на claude.ai».
    Web(u64),
    /// «Забрать сюда».
    Teleport(u64),
    /// «Убрать из списка».
    Forget(u64),
    /// The folder menu's «Облако claude.ai»: the next chat there.
    Pick,
}

/// Session `t`'s row in `r`, under «Облако».
pub(in crate::ui) fn row(b: &mut B, app: &BrainApp, t: &Task, r: RectF, m: &mut dyn Measure) {
    let selected = app.cloud().open == Some(t.key);
    if selected {
        crate::ui::sidebar::open(b, "side-cloud-sel", r);
    } else {
        crate::ui::sidebar::lit(b, "side-cloud-lit", r);
    }
    b.hit(r, BrainAction::Cloud(CloudAction::Open(t.key)));
    let mut right = r.x + r.w - 10.0;
    if t.state() == nova_brain::cloud::State::Failed {
        let at = RectF::new(right - 15.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
        b.icon(at, Icon::Alert, b.theme.accent.danger);
        right -= 22.0;
    } else if t.session.is_none() {
        // Still starting: the agent's ring, as a chat at work.
        let a = &b.theme.accent;
        let (from, to) = (a.agent_from, a.agent_to);
        let ring = RectF::new(right - 14.0, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0);
        b.icon(ring, Icon::Ring, to.with_alpha(0.35));
        b.icon(ring, Icon::Arc(200), from);
        right -= 22.0;
    } else {
        let ts = b.ts(11.5, 400, b.p.text_tertiary);
        let ago = crate::ui::sidebar::history::ago(crate::ui::sidebar::clock().now_ms - t.started);
        let w = m.text_width(&ago, &ts);
        b.line(right - w, r.y, r.h, ago, ts);
        right -= w + 8.0;
    }
    let x = r.x + crate::ui::sidebar::TEXT;
    let ts = b.ts(13.5, if selected { 600 } else { 400 }, b.text1());
    b.line(x, r.y, r.h, m.ellipsize(&t.title, right - x, &ts), ts);
}

/// The composer's chip while the cloud has it: the cloud, the folder's
/// name and «облако»; a new chat's opens the folder menu. Its width.
pub(in crate::ui) fn chip(b: &mut B, app: &BrainApp, x: f32, y: f32, h: f32, m: &mut dyn Measure) -> f32 {
    let folder = app.cloud_shown().map_or(app.new_chat.cwd.as_str(), |t| t.folder.as_str());
    let name = folder.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("/");
    let label = format!("{name} · {}", w::on_cloud());
    let st = b.ts(12.5, 500, b.text2());
    let width = 28.0 + m.text_width(&label, &st) + 12.0;
    let r = RectF::new(x, y, width, h);
    let accent = b.theme.accent.nova;
    let tint = accent.with_alpha(if b.dark { 0.14 } else { 0.10 });
    b.plate("chip-cloud", r, nova_paint::PlateStyle { ring: accent.with_alpha(0.30), ..nova_paint::PlateStyle::fill(h / 2.0, tint, tint) });
    b.icon(RectF::new(x + 9.0, y + (h - 14.0) / 2.0, 14.0, 14.0), Icon::Cloud, accent);
    b.line(x + 28.0, y, h, label, nova_paint::TextStyle { color: accent, ..st });
    if app.current.is_none() && app.cloud().open.is_none() {
        b.hit(r, BrainAction::ChipMenu(nova_brain::models::Chip::Folder));
    }
    width
}

/// What a cloud action is to a person (the accessibility tree).
pub(crate) fn spec(app: &BrainApp, a: &CloudAction) -> nova_app::access::Spec {
    use nova_app::access::{Role::*, Spec};
    match a {
        CloudAction::Open(key) => {
            let t = app.cloud().get(*key);
            let state = t.map_or("", Task::said_state);
            let title = t.map(|t| t.title.clone()).unwrap_or_default();
            Spec::called(ListItem, title).value(state).checked(app.cloud().open == Some(*key))
        }
        CloudAction::Web(_) => Spec::called(Button, w::open_web()),
        CloudAction::Teleport(_) => Spec::called(Button, w::take_here()),
        CloudAction::Forget(_) => Spec::called(Button, w::forget()),
        CloudAction::Pick => Spec::called(MenuItem, w::choice()).checked(app.cloud().next),
    }
}

/// Do a cloud action.
pub(crate) fn act(app: &mut BrainApp, a: CloudAction) {
    match a {
        CloudAction::Open(key) => app.open_cloud(key),
        CloudAction::Web(key) => {
            if let Some(url) = app.cloud().get(key).and_then(Task::url) {
                if let Err(err) = nova_launch::spawn_reaped(std::process::Command::new("xdg-open").arg(&url)) {
                    tracing::warn!(%err, url, "cannot open the cloud session");
                }
            }
        }
        CloudAction::Teleport(key) => app.cloud_teleport(key),
        CloudAction::Forget(key) => app.cloud_forget(key),
        CloudAction::Pick => {
            app.menu.open = false;
            app.pick_cloud(true);
        }
    }
}
