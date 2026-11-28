// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «MCP-серверы» of «Настроить», as Claude Code's `/mcp`: how many servers
//! are in each state, then each with where it comes from, how it is
//! reached or what is wrong, its state in words and what to do about it —
//! «Войти» for one that wants a sign-in (with «Отменить» while the browser
//! waits), «Переподключить» for a failed one, «Разрешить» for a project's
//! server not approved, claude.ai for a plugin's placeholder (gmail,
//! google calendar: the account's connector stands for it), «Удалить» for
//! the user's own, and a switch. «Добавить сервер» opens a form above them.

use super::{list, mark, Area, KitAction};
use crate::ui::field::{FieldSpots, FIELD_H};
use crate::ui::{BrainAction, B};
use crate::words::kit::servers as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::form::Field;
use nova_brain::kit::read::From;
use nova_brain::kit::servers::rows::counts;
use nova_brain::kit::servers::{Act, Row, Scope, Status};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint, Toggle};
use nova_theme::Color;

/// A press on the tab.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerAction {
    /// «Войти»: Claude Code's sign-in, in the browser.
    Login(String),
    CancelLogin,
    /// The sign-in's address again, in case the browser did not open.
    OpenAddress,
    Reconnect(String),
    /// Server `.0` on (`true`) or off; for a project's server waiting, «Разрешить».
    Turn(String, bool),
    /// «Удалить»: the first press asks, the second removes.
    Remove(String),
    /// claude.ai's connectors, where a connector is set up.
    Account,
    /// Check them all again.
    Refresh,
    /// «Добавить сервер» open or closed.
    Adding(bool),
    Scope(Scope),
    Sse(bool),
    Add,
}

fn act(a: ServerAction) -> BrainAction {
    BrainAction::Kit(KitAction::Servers(a))
}

/// How many servers the tab lists (its count on the tab).
pub(super) fn count(app: &BrainApp, _: &nova_brain::kit::read::Found) -> usize {
    app.kit_servers().len()
}

/// The tab under the tabs.
pub(super) fn body(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) {
    let rows = app.kit_servers();
    let s = &app.projects.kit.servers;
    // The buttons at the right, the counts in what is left.
    let add = Button::new(w::add_server(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1]));
    let mut right = a.x + a.w - add.width(m);
    b.button("ks-add", right, a.y, add, act(ServerAction::Adding(!s.adding)), m);
    let refresh = Button::new(w::refresh(), Size::S).disabled(s.checking());
    right -= 8.0 + refresh.width(m);
    b.button("ks-refresh", right, a.y, refresh, act(ServerAction::Refresh), m);
    tally(b, &rows, a.x, a.y, right - 12.0 - a.x, m);
    let mut y = a.y + Size::S.height() + 12.0;
    let running = s.checking().then(w::checking);
    y = super::plugins::said(b, a, y, running, s.said.as_ref(), m);
    if let Some(signing) = s.signing() {
        y = waiting(b, a, y, &signing.name, signing.address.is_some(), m);
    }
    if s.adding {
        y = form(b, app, spots, a, y, m);
    }
    let note = match (app.kit_states().is_some(), app.projects.kit.servers.list_failed()) {
        (true, _) => w::servers_note().to_string(),
        (false, Some(why)) => w::list_failed(why),
        (false, None) => w::servers_checked().to_string(),
    };
    y = super::note(b, a, y, &note, m);
    let mut scroll = app.projects.kit.scroll;
    let app_ref: &BrainApp = app;
    let end = list(b, &mut scroll, a, y, rows.len(), &mut |b, i, at| server(b, app_ref, &rows, &rows[i], at, m));
    app.projects.kit.scroll = scroll;
    if rows.iter().all(|r| r.from == From::Nova) {
        super::empty(b, a, end, w::no_servers(), m);
    }
}

/// A state's word and colour.
fn look(b: &B, s: Option<Status>) -> (&'static str, Color) {
    let a = &b.theme.accent;
    match s {
        Some(Status::Connected) => (w::mcp_connected(), a.success),
        Some(Status::NeedsAuth) => (w::mcp_needs_auth(), a.warning),
        Some(Status::Failed) => (w::mcp_failed(), a.danger),
        Some(Status::NotConfigured) => (w::mcp_not_configured(), b.p.text_tertiary),
        Some(Status::Approval) => (w::mcp_approval(), a.warning),
        Some(Status::Disabled) => (w::mcp_disabled(), b.p.text_tertiary),
        Some(Status::Connecting) => (w::mcp_pending(), b.p.text_tertiary),
        Some(Status::Other) | None => (w::mcp_unknown(), b.p.text_tertiary),
    }
}

/// How many are in each state, as dots and words from `x` in `room`.
fn tally(b: &mut B, rows: &[Row], x: f32, y: f32, room: f32, m: &mut dyn Measure) {
    let st = b.ts(12.5, 500, b.text2());
    let mut cx = x;
    for (status, n) in counts(rows) {
        let (_, color) = look(b, Some(status));
        let text = format!("{n} {}", tally_word(status));
        let tw = m.text_width(&text, &st);
        if cx + 14.0 + tw > x + room {
            break;
        }
        dot(b, cx, y + (Size::S.height() - 7.0) / 2.0, color);
        b.line(cx + 12.0, y, Size::S.height(), &text, st);
        cx += 12.0 + tw + 14.0;
    }
}

/// A state's word after a count.
fn tally_word(s: Status) -> &'static str {
    match s {
        Status::Connected => w::n_connected(),
        Status::NeedsAuth => w::n_needs_auth(),
        Status::Failed => w::n_failed(),
        Status::NotConfigured => w::n_not_configured(),
        Status::Approval => w::n_approval(),
        Status::Disabled => w::n_disabled(),
        Status::Connecting | Status::Other => w::n_pending(),
    }
}

fn dot(b: &mut B, x: f32, y: f32, color: Color) {
    b.plate("kp-state", RectF::new(x, y, 7.0, 7.0), PlateStyle::fill(3.5, color, color));
}

/// «Жду вход в браузере» with the address again and «Отменить»; returns the y below.
fn waiting(b: &mut B, a: Area, y: f32, name: &str, address: bool, m: &mut dyn Measure) -> f32 {
    let h = Size::S.height() + 16.0;
    let r = RectF::new(a.x, y, a.w, h);
    b.frost("ks-wait", r, 12.0);
    let cancel = Button::new(w::cancel(), Size::S);
    let mut right = r.x + r.w - 8.0 - cancel.width(m);
    b.button("ks-cancel", right, y + 8.0, cancel, act(ServerAction::CancelLogin), m);
    if address {
        let again = Button::new(w::open_address(), Size::S);
        right -= 8.0 + again.width(m);
        b.button("ks-again", right, y + 8.0, again, act(ServerAction::OpenAddress), m);
    }
    let st = b.ts(13.0, 500, b.text1());
    b.line(r.x + 14.0, y, h, m.ellipsize(&w::waiting_sign_in(name), right - r.x - 26.0, &st), st);
    y + h + 10.0
}

/// «Добавить сервер»: its fields, where it goes, SSE for an address, «Добавить»; returns the y below.
fn form(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, a: Area, y: f32, m: &mut dyn Measure) -> f32 {
    let s = &app.projects.kit.servers;
    let nw = (a.w * 0.3).min(200.0);
    super::field(b, app, spots, Field::ServerName, RectF::new(a.x, y, nw, FIELD_H), w::name_hint(), m);
    super::field(b, app, spots, Field::ServerHow, RectF::new(a.x + nw + 8.0, y, a.w - nw - 8.0, FIELD_H), w::how_hint(), m);
    let y = y + FIELD_H + 8.0;
    super::field(b, app, spots, Field::ServerEnv, RectF::new(a.x, y, a.w, FIELD_H), w::env_hint(), m);
    let y = y + FIELD_H + 10.0;
    let mut x = a.x;
    let chosen = Tint::Accent(b.theme.accent.chosen[1]);
    for scope in Scope::ALL {
        let chip = Button::new(scope_name(scope), Size::S);
        let chip = if s.scope == scope { chip.tint(chosen) } else { chip };
        x += b.button("ks-scope", x, y, chip, act(ServerAction::Scope(scope)), m) + 6.0;
    }
    let how = app.projects.kit.form.text(Field::ServerHow).trim_start();
    if how.starts_with("http://") || how.starts_with("https://") {
        let chip = Button::new(w::sse(), Size::S);
        let chip = if s.sse { chip.tint(chosen) } else { chip };
        b.button("ks-sse", x + 10.0, y, chip, act(ServerAction::Sse(!s.sse)), m);
    }
    let go = Button::new(w::add(), Size::S).tint(chosen).disabled(s.doing().is_some());
    b.button("ks-go", a.x + a.w - go.width(m), y, go, act(ServerAction::Add), m);
    y + Size::S.height() + 14.0
}

/// Where a server goes, as its chip says it.
pub(crate) fn scope_name(s: Scope) -> &'static str {
    match s {
        Scope::Local => w::scope_local(),
        Scope::Project => w::scope_project(),
        Scope::User => w::scope_user(),
    }
}

/// A server: its name, where it comes from, what it is or what is wrong,
/// its state, what to do, its switch.
fn server(b: &mut B, app: &BrainApp, rows: &[Row], r: &Row, at: RectF, m: &mut dyn Measure) {
    let s = &app.projects.kit.servers;
    let off = matches!(r.status, Some(Status::Disabled | Status::NotConfigured));
    b.frost("kp-row", at, 14.0);
    mark(b, at, Icon::Server, off);
    let mut right = at.x + at.w - 14.0;
    let busy = s.doing().is_some() || s.signing().is_some();
    // The switch: not for NovaOS's own (every chat has it) nor a placeholder (nothing to turn on).
    if r.from != From::Nova && !r.stub() && r.status != Some(Status::Approval) {
        let (tw, th) = nova_paint::toggle::SIZE;
        let (tx, ty) = (right - tw, at.y + (at.h - th) / 2.0);
        crate::ui::sudo::toggle(b, tx, ty, !off);
        if !busy {
            b.hit(Toggle::rect(tx, ty), act(ServerAction::Turn(r.name.clone(), off)));
        }
        right = tx - 12.0;
    }
    let by = at.y + (at.h - Size::S.height()) / 2.0;
    for (label, action) in buttons(r, s.armed.as_deref()) {
        let button = Button::new(label, Size::S).disabled(busy && action != ServerAction::Account);
        right -= button.width(m);
        b.button("ks-row", right, by, button, act(action), m);
        right -= 8.0;
    }
    // Its state, or what is being done to it; NovaOS's own, before a chat says, none.
    let shown = match s.doing().filter(|(n, _)| *n == r.name) {
        Some((_, a)) => Some((doing(a), b.p.text_tertiary)),
        None if r.from == From::Nova && r.status.is_none() => None,
        None => Some(look(b, r.status)),
    };
    if let Some((word, color)) = shown {
        let st = b.ts(12.0, 500, b.text2());
        let ww = m.text_width(word, &st);
        b.line(right - 4.0 - ww, at.y, at.h, word, st);
        dot(b, right - 4.0 - ww - 13.0, at.y + (at.h - 7.0) / 2.0, color);
        right -= 4.0 + ww + 13.0 + 14.0;
    }
    let room = (right - at.x - 42.0).max(40.0);
    let tx = at.x + 42.0;
    let ns = b.ts(14.0, 500, if off { b.text2() } else { b.text1() });
    let name = m.ellipsize(&r.shown, room, &ns);
    let nw = m.text_width(&name, &ns);
    b.line(tx, at.y + 9.0, 20.0, name, ns);
    let gs = b.ts(11.5, 400, b.p.text_tertiary);
    if room - nw > 40.0 {
        b.line(tx + nw + 8.0, at.y + 10.0, 20.0, m.ellipsize(&super::from(&r.from), room - nw - 8.0, &gs), gs);
    }
    let (under, mono, warn) = under(r, rows);
    let us = if mono { b.mono(12.0, b.text2()) } else { b.ts(12.5, 400, if warn { b.theme.accent.danger } else { b.text2() }) };
    b.line(tx, at.y + 29.0, 18.0, m.ellipsize(&under, room, &us), us);
}

/// What can be done about `r`, rightmost first.
fn buttons(r: &Row, armed: Option<&str>) -> Vec<(&'static str, ServerAction)> {
    let mut out = Vec::new();
    if r.scope.is_some() {
        let label = if armed == Some(r.name.as_str()) { w::really_remove() } else { w::remove() };
        out.push((label, ServerAction::Remove(r.name.clone())));
    }
    match r.status {
        _ if r.stub() => out.push((w::on_account(), ServerAction::Account)),
        Some(Status::NeedsAuth) => out.push((w::sign_in(), ServerAction::Login(r.name.clone()))),
        Some(Status::Failed) => out.push((w::reconnect(), ServerAction::Reconnect(r.name.clone()))),
        Some(Status::Approval) => out.push((w::allow(), ServerAction::Turn(r.name.clone(), true))),
        _ => {}
    }
    out
}

/// The line under a server's name: what is wrong, what a placeholder
/// stands for, what NovaOS's or claude.ai's is, else how it is reached
/// (`mono`); `warn` when it says what went wrong.
fn under(r: &Row, rows: &[Row]) -> (String, bool, bool) {
    if r.stub() {
        let said = match r.connector(rows) {
            Some(c) => w::stub_with(&c.name, look_word(c.status)),
            None => w::stub_without(&r.shown),
        };
        return (said, false, false);
    }
    if !r.issue.is_empty() {
        return (r.issue.clone(), false, true);
    }
    match r.from {
        From::Nova => (w::nova_server().into(), false, false),
        From::Account if r.how.is_empty() => (w::account_server().into(), false, false),
        _ => (r.how.clone(), true, false),
    }
}

/// A state's word alone.
fn look_word(s: Option<Status>) -> &'static str {
    match s {
        Some(Status::Connected) => w::mcp_connected(),
        Some(Status::NeedsAuth) => w::mcp_needs_auth(),
        Some(Status::Failed) => w::mcp_failed(),
        Some(Status::Disabled) => w::mcp_disabled(),
        _ => w::mcp_unknown(),
    }
}

fn doing(a: Act) -> &'static str {
    match a {
        Act::Reconnect => w::reconnecting(),
        Act::Turn(true) => w::turning_on(),
        Act::Turn(false) => w::turning_off(),
        Act::Remove => w::removing(),
        Act::Add => w::adding(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
