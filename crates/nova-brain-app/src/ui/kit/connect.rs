// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Подключения» on the «Плагины» tab: Telegram's row (connected as whom,
//! «Подключить» or «Отключить») above the claude.ai connectors the
//! servers' check found (Gmail, Calendar: «Войти» opens claude.ai), and,
//! while Telegram is being connected, its steps in place of the tab
//! ([`nova_brain::kit::connect`]): a bar of three, what is asked with its
//! fields, the QR code to scan, what was wrong, the buttons.

use super::servers::ServerAction;
use super::{Area, KitAction};
use crate::ui::field::FieldSpots;
use crate::ui::{BrainAction, B};
use crate::words::kit::connect as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::connect::protocol::{Status, Step, Way};
use nova_brain::kit::form::Field;
use nova_brain::kit::read::From;
use nova_brain::kit::servers::Status as Mcp;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle, Tint};
use nova_theme::Color;

/// A press about connecting.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectAction {
    Start,
    /// The step's answer, from its fields.
    Next,
    Use(Way),
    /// «Отмена», or «Готово» once connected.
    Close,
    /// «Ещё раз» after it failed.
    Again,
    /// «Отключить»: the first press asks.
    Disconnect,
    /// my.telegram.org in the browser, for the app key.
    Site,
    /// The sign-in's address in the browser again.
    Browser,
}

fn act(a: ConnectAction) -> BrainAction {
    BrainAction::Kit(KitAction::Connect(a))
}

const ROW: f32 = super::ROW;
/// Telegram's own blue, its tile's colour.
const TELEGRAM: Color = Color::hex(0x229ed9);
/// How wide the steps' fields and their buttons' row are: one column, read at a glance.
const COLUMN: f32 = 460.0;
/// The QR code's side, quiet zone included: big enough for a phone at arm's length.
const QR: f32 = 184.0;

/// The group from `y`: its rows. Returns the y below.
pub(super) fn group(b: &mut B, app: &BrainApp, a: Area, y: f32, m: &mut dyn Measure) -> f32 {
    let hs = b.ts(11.5, 600, b.p.text_tertiary);
    b.line(a.x + 2.0, y, 18.0, w::group().to_uppercase(), hs);
    let mut y = y + 24.0;
    telegram(b, app, RectF::new(a.x, y, a.w, ROW), m);
    y += ROW + super::GAP;
    // claude.ai's connectors: a row each where a sign-in is wanted, the connected ones named on one line.
    let rows = app.kit_servers();
    let accounts: Vec<_> = rows.iter().filter(|r| r.from == From::Account).collect();
    for row in accounts.iter().filter(|r| r.status != Some(Mcp::Connected)) {
        account(b, &row.shown, row.status, RectF::new(a.x, y, a.w, ROW), m);
        y += ROW + super::GAP;
    }
    let connected: Vec<&str> = accounts.iter().filter(|r| r.status == Some(Mcp::Connected)).map(|r| r.shown.trim_start_matches("claude.ai ")).collect();
    if !connected.is_empty() {
        y = super::note(b, a, y + 2.0, &w::also_connected(&connected.join(", ")), m) - 8.0;
    }
    y + 10.0
}

/// A tile with a letter at a row's left: the service's mark.
fn tile(b: &mut B, at: RectF, color: Color, letter: &str) {
    let r = RectF::new(at.x + 11.0, at.y + (at.h - 26.0) / 2.0, 26.0, 26.0);
    b.plate("kc-tile", r, PlateStyle::fill(7.0, color, color));
    let ts = b.ts(14.0, 700, Color::WHITE);
    b.line(r.x + 8.0, r.y, 26.0, letter, ts);
}

fn telegram(b: &mut B, app: &BrainApp, at: RectF, m: &mut dyn Measure) {
    let c = &app.projects.kit.connect;
    b.frost("kc-row", at, 14.0);
    tile(b, at, TELEGRAM, "T");
    let (under, connected) = match (&c.status, c.account()) {
        (_, Some(u)) if u.username.is_empty() => (w::connected_as(&u.name), true),
        (_, Some(u)) => (w::connected_as(&format!("{} (@{})", u.name, u.username)), true),
        (None, _) => (w::checking().to_string(), false),
        (Some(Err(why)), _) => (why.clone(), false),
        (Some(Ok(Status { error: Some(why), .. })), _) => (why.clone(), false),
        (Some(Ok(_)), _) => (w::about().to_string(), false),
    };
    let button = match connected {
        true if c.armed => Button::new(w::really_disconnect(), Size::S),
        true => Button::new(w::disconnect(), Size::S),
        false => Button::new(w::connect(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])),
    };
    let button = button.disabled(c.disconnecting || matches!(c.status, Some(Err(_))));
    let bx = at.x + at.w - 14.0 - button.width(m);
    let action = if connected { ConnectAction::Disconnect } else { ConnectAction::Start };
    b.button("kc-telegram", bx, at.y + (at.h - Size::S.height()) / 2.0, button, act(action), m);
    super::lines(b, at, bx - at.x - 54.0, w::telegram(), "", &under, false, m);
}

/// A claude.ai connector: connected, or «Войти» on claude.ai.
fn account(b: &mut B, name: &str, status: Option<Mcp>, at: RectF, m: &mut dyn Measure) {
    b.frost("kc-row", at, 14.0);
    let name = name.trim_start_matches("claude.ai ");
    let mark = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    tile(b, at, b.theme.accent.nova, &mark);
    let right = at.x + at.w - 14.0;
    let room = if status == Some(Mcp::Connected) {
        let st = b.ts(12.5, 500, b.theme.accent.success);
        let text = format!("● {}", w::connected());
        let tw = m.text_width(&text, &st);
        b.line(right - tw, at.y, at.h, text, st);
        right - tw - at.x - 54.0
    } else {
        let button = Button::new(w::sign_in(), Size::S);
        let bx = right - button.width(m);
        b.button("kc-account", bx, at.y + (at.h - Size::S.height()) / 2.0, button, BrainAction::Kit(KitAction::Servers(ServerAction::Account)), m);
        bx - at.x - 54.0
    };
    super::lines(b, at, room, name, "", w::via_account(), false, m);
}

/// Which of the three the step is.
fn stage(step: Option<&Step>) -> usize {
    match step {
        None | Some(Step::AppKeys | Step::SignIn { .. }) => 1,
        Some(Step::Done(_)) => 3,
        Some(_) => 2,
    }
}

/// The steps in place of the tab.
pub(super) fn sheet(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) {
    let Some(sheet) = app.projects.kit.connect.sheet.clone() else { return };
    // The steps scroll in the page's view, as its lists do: a short window still reaches the buttons.
    let view = RectF::new(a.main.x, a.y, a.main.w, (a.bottom - a.y).max(0.0));
    // Kept within the steps as last drawn before drawing, so a wheel past their end shows no empty frame.
    let scroll = app.projects.kit.scroll.clamp(0.0, (sheet.height - view.h).max(0.0));
    b.clip(Some(view));
    let top = a.y - scroll;
    let mut y = top;
    let seg = (a.w - 12.0) / 3.0;
    for i in 0..3 {
        let on = i < stage(sheet.step.as_ref());
        let color = if on { b.theme.accent.chosen[1] } else { b.p.track };
        b.plate("kc-bar", RectF::new(a.x + i as f32 * (seg + 6.0), y, seg, 4.0), PlateStyle::fill(2.0, color, color));
    }
    y += 20.0;
    let title = |b: &mut B, y: f32, text: &str| {
        let ts = b.ts(16.0, 600, b.text1());
        b.line(a.x, y, 24.0, text, ts);
        y + 28.0
    };
    let ok = Tint::Accent(b.theme.accent.chosen[1]);
    let end = match &sheet.step {
        None => {
            y = title(b, y, w::telegram());
            y = super::note(b, a, y, w::starting(), m);
            buttons(b, a, y, None, &[(w::cancel(), ConnectAction::Close, None)], m)
        }
        Some(Step::SignIn { at, .. }) => {
            y = title(b, y, w::sign_title());
            y = text(b, a, y, &w::sign_lead(at), b.text1(), m);
            y = super::note(b, a, y + 6.0, w::sign_once(), m);
            let again = Some((w::open_again(), ConnectAction::Browser));
            buttons(b, a, y, again, &[(w::by_hand(), ConnectAction::Use(Way::Manual), None), (w::cancel(), ConnectAction::Close, None)], m)
        }
        Some(Step::AppKeys) => {
            y = title(b, y, w::keys_title());
            for line in [w::keys_lead(), w::keys_step1(), w::keys_step2()] {
                y = text(b, a, y, line, b.text2(), m);
            }
            y = labelled(b, app, spots, a, y + 6.0, w::api_id(), Field::TgApiId, m);
            y = labelled(b, app, spots, a, y, w::api_hash(), Field::TgApiHash, m);
            y = wrong(b, a, y, sheet.wrong.as_ref(), m);
            y = super::note(b, a, y + 4.0, w::keys_mac(), m);
            let next = (w::next(), ConnectAction::Next, Some(ok));
            buttons(b, a, y, Some((w::open_site(), ConnectAction::Site)), &[(w::cancel(), ConnectAction::Close, None), next], m)
        }
        Some(Step::Qr { modules, .. }) => {
            y = title(b, y, w::qr_title());
            y = text(b, a, y, w::qr_lead(), b.text2(), m) + 6.0;
            code(b, modules, a.x, y);
            let tx = a.x + QR + 18.0;
            let mut ty = y + 30.0;
            for line in [w::qr_step1(), w::qr_step2(), w::qr_step3()] {
                let st = b.ts(13.5, 500, b.text1());
                b.line(tx, ty, 24.0, line, st);
                ty += 26.0;
            }
            let ns = b.ts(12.0, 400, b.p.text_tertiary);
            b.line(tx, ty + 4.0, 18.0, w::qr_renews(), ns);
            buttons(b, a, y + QR + 16.0, Some((w::by_phone(), ConnectAction::Use(Way::Phone))), &[(w::cancel(), ConnectAction::Close, None)], m)
        }
        Some(Step::Phone) => {
            y = title(b, y, w::phone_title());
            y = text(b, a, y, w::phone_lead(), b.text2(), m);
            y = labelled(b, app, spots, a, y + 6.0, "", Field::TgPhone, m);
            y = wrong(b, a, y, sheet.wrong.as_ref(), m);
            let next = (w::next(), ConnectAction::Next, Some(ok));
            buttons(b, a, y, Some((w::by_qr(), ConnectAction::Use(Way::Qr))), &[(w::cancel(), ConnectAction::Close, None), next], m)
        }
        Some(Step::Code { phone }) => {
            y = title(b, y, w::code_title());
            y = text(b, a, y, &w::code_lead(phone), b.text2(), m);
            y = labelled(b, app, spots, a, y + 6.0, "", Field::TgCode, m);
            y = wrong(b, a, y, sheet.wrong.as_ref(), m);
            let next = (w::next(), ConnectAction::Next, Some(ok));
            buttons(b, a, y, Some((w::by_qr(), ConnectAction::Use(Way::Qr))), &[(w::cancel(), ConnectAction::Close, None), next], m)
        }
        Some(Step::Password { hint }) => {
            y = title(b, y, w::password_title());
            let lead = if hint.is_empty() { w::password_lead_bare().to_string() } else { w::password_lead(hint) };
            y = text(b, a, y, &lead, b.text2(), m);
            y = labelled(b, app, spots, a, y + 6.0, w::password(), Field::TgPassword, m);
            y = wrong(b, a, y, sheet.wrong.as_ref(), m);
            y = super::note(b, a, y + 4.0, w::password_note(), m);
            let next = (w::sign_in(), ConnectAction::Next, Some(ok));
            buttons(b, a, y, None, &[(w::cancel(), ConnectAction::Close, None), next], m)
        }
        Some(Step::Done(account)) => {
            y = title(b, y, w::done_title());
            let who = if account.username.is_empty() { account.name.clone() } else { format!("{} (@{})", account.name, account.username) };
            y = text(b, a, y, &who, b.text1(), m);
            if !account.device.is_empty() {
                y = text(b, a, y, &w::device(&account.device), b.text2(), m);
            }
            y = rights(b, app, a, y + 8.0, m);
            y = super::note(b, a, y + 4.0, w::agents_see(), m);
            buttons(b, a, y, None, &[(w::done(), ConnectAction::Close, Some(ok))], m)
        }
        Some(Step::Failed(why)) => {
            y = title(b, y, w::failed_title());
            y = text(b, a, y, why, b.theme.accent.danger, m);
            buttons(b, a, y + 6.0, None, &[(w::cancel(), ConnectAction::Close, None), (w::again(), ConnectAction::Again, Some(ok))], m)
        }
        Some(Step::Wrong { .. }) => y,
    };
    b.clip(None);
    app.projects.kit.scroll = scroll.clamp(0.0, (end - top - view.h).max(0.0));
    if let Some(s) = app.projects.kit.connect.sheet.as_mut() {
        s.height = end - top;
    }
    if sheet.waiting {
        let st = b.ts(12.5, 500, b.text2());
        b.line(a.x, a.bottom - 22.0, 18.0, w::checking_answer(), st);
    }
}

/// Wrapped text from `y` in `color`; returns the y below.
fn text(b: &mut B, a: Area, y: f32, text: &str, color: Color, m: &mut dyn Measure) -> f32 {
    let st = b.ts(13.0, 400, color);
    let mut y = y;
    for r in nova_paint::wrap::ranges(text, a.w - 4.0, &st, m) {
        b.line(a.x, y, 20.0, text[r].trim(), st);
        y += 20.0;
    }
    y
}

/// A field with its label above (none when `label` is empty); returns the y below.
#[allow(clippy::too_many_arguments)] // a drawing step: where, the label, the field and the measure
fn labelled(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, a: Area, y: f32, label: &str, f: Field, m: &mut dyn Measure) -> f32 {
    let mut y = y;
    if !label.is_empty() {
        let ls = b.ts(12.0, 500, b.text2());
        b.line(a.x + 2.0, y, 18.0, label, ls);
        y += 20.0;
    }
    let w = a.w.min(COLUMN);
    super::field(b, app, spots, f, RectF::new(a.x, y, w, crate::ui::field::FIELD_H), "", m);
    y + crate::ui::field::FIELD_H + 10.0
}

/// What was wrong with the last answer, in red; returns the y below.
fn wrong(b: &mut B, a: Area, y: f32, wrong: Option<&(String, String)>, m: &mut dyn Measure) -> f32 {
    match wrong {
        Some((_, why)) => text(b, a, y, why, b.theme.accent.danger, m) + 4.0,
        None => y,
    }
}

/// What agents may do, as tg's settings say.
fn rights(b: &mut B, app: &BrainApp, a: Area, y: f32, m: &mut dyn Measure) -> f32 {
    let status = app.projects.kit.connect.status.as_ref().and_then(|s| s.as_ref().ok());
    let policy = status.map(|s| &s.policy);
    let level = |action: &str| match policy.and_then(|p| p.get(action)).map(String::as_str) {
        Some("allow") => w::level_allow(),
        Some("deny") => w::level_deny(),
        _ => w::level_ask(),
    };
    let voice = if status.is_some_and(|s| !s.voice) { w::no_voice_key() } else { level("voice") };
    let rows = [
        (w::may_read(), level("read")),
        (w::may_send(), level("send")),
        (w::may_send_file(), level("send_file")),
        (w::may_mark_read(), level("mark_read")),
        (w::may_voice(), voice),
    ];
    let (ns, vs) = (b.ts(13.0, 400, b.text1()), b.ts(13.0, 400, b.text2()));
    let mut y = y;
    for (what, how) in rows {
        b.line(a.x + 2.0, y, 24.0, what, ns);
        let vw = m.text_width(how, &vs);
        b.line(a.x + a.w.min(COLUMN) - vw, y, 24.0, how, vs);
        y += 24.0;
    }
    y
}

/// The buttons' row at `y`: a quiet one at the left, the rest at the right, the main one last.
/// Returns the y below the row.
fn buttons(b: &mut B, a: Area, y: f32, left: Option<(&str, ConnectAction)>, right: &[(&str, ConnectAction, Option<Tint>)], m: &mut dyn Measure) -> f32 {
    let y = y + 8.0;
    if let Some((label, action)) = left {
        b.button("kc-left", a.x, y, Button::new(label, Size::S), act(action), m);
    }
    let mut x = a.x + a.w.min(COLUMN);
    for (label, action, tint) in right.iter().rev() {
        let button = Button::new(label, Size::M);
        let button = match tint {
            Some(t) => button.tint(*t),
            None => button,
        };
        x -= button.width(m);
        b.button("kc-button", x, y, button, act(action.clone()), m);
        x -= 8.0;
    }
    y + Size::M.height() + 12.0
}

/// The QR code at (`x`, `y`): white with a quiet zone, dark modules drawn
/// as runs along each row (fewer plates than one a module).
fn code(b: &mut B, modules: &[Vec<bool>], x: f32, y: f32) {
    let n = modules.len().max(1) as f32;
    let quiet = 4.0;
    let unit = (QR / (n + 2.0 * quiet)).floor().max(1.0);
    let side = unit * (n + 2.0 * quiet);
    b.plate("kc-qr", RectF::new(x, y, side, side), PlateStyle::fill(10.0, Color::WHITE, Color::WHITE));
    let ink = Color::hex(0x111111);
    let at = |i: usize| quiet * unit + i as f32 * unit;
    for (r, row) in modules.iter().enumerate() {
        let mut c = 0;
        while c < row.len() {
            if !row[c] {
                c += 1;
                continue;
            }
            let start = c;
            while c < row.len() && row[c] {
                c += 1;
            }
            let rect = RectF::new(x + at(start), y + at(r), (c - start) as f32 * unit, unit);
            b.plate("kc-qr-run", rect, PlateStyle::fill(0.0, ink, ink));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app_on, texts};
    use super::*;
    use nova_brain::kit::connect::protocol::Account;
    use nova_brain::kit::connect::Sheet;
    use nova_brain::kit::Tab;

    fn with_sheet(step: Step) -> BrainApp {
        let mut a = app_on(Tab::Plugins);
        a.projects.kit.connect.sheet = Some(Sheet { step: Some(step), ..Sheet::default() });
        a
    }

    #[test]
    fn the_row_offers_to_connect_and_a_connected_one_names_whom() {
        let mut a = app_on(Tab::Plugins);
        a.projects.kit.connect.status = Some(Ok(Status::default()));
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "ПОДКЛЮЧЕНИЯ") && said.iter().any(|t| t == "Подключить"), "{said:?}");
        assert!(hits.contains(&act(ConnectAction::Start)));
        let me = Account { name: "владелец".into(), username: "demo".into(), device: String::new() };
        a.projects.kit.connect.status = Some(Ok(Status { session: true, user: Some(me), ..Status::default() }));
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "Подключено: владелец (@demo)"), "{said:?}");
        assert!(hits.contains(&act(ConnectAction::Disconnect)) && !hits.contains(&act(ConnectAction::Start)));
    }

    #[test]
    fn connected_claude_ai_connectors_are_one_line_and_one_to_sign_in_is_a_row() {
        use nova_brain::kit::servers::list::Listed;
        let mut a = app_on(Tab::Plugins);
        let listed = |name: &str, status| Listed { name: name.into(), how: "https://x".into(), status, issue: String::new() };
        let folder = a.kit_folder();
        a.projects.kit.servers.listed_in(folder, vec![
            listed("claude.ai Gmail", Mcp::NeedsAuth),
            listed("claude.ai Notion", Mcp::Connected),
            listed("claude.ai Google Drive", Mcp::Connected),
        ]);
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "Gmail") && !said.iter().any(|t| t == "Notion"), "{said:?}");
        assert!(said.iter().any(|t| t.contains("Подключено через claude.ai: Notion, Google Drive")), "{said:?}");
        assert!(hits.contains(&BrainAction::Kit(KitAction::Servers(ServerAction::Account))), "«Войти» for Gmail");
    }

    #[test]
    fn the_sign_in_step_asks_for_no_key_and_says_it_is_not_telegrams_login() {
        let mut a = with_sheet(Step::SignIn { url: "https://admin.example.org/oauth/authorize?x=1".into(), at: "kb.example.org".into() });
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == w::sign_title()) && said.iter().any(|t| t.contains("kb.example.org")), "{said:?}");
        assert!(!said.iter().any(|t| t.contains("api_id")), "no key is asked: {said:?}");
        for action in [ConnectAction::Browser, ConnectAction::Use(Way::Manual), ConnectAction::Close] {
            assert!(hits.contains(&act(action.clone())), "{action:?}");
        }
        assert!(!hits.contains(&act(ConnectAction::Next)));
    }

    #[test]
    fn the_qr_step_draws_the_code_and_offers_the_phone() {
        let modules = vec![vec![true, true, false], vec![false, true, false], vec![true, false, true]];
        let mut a = with_sheet(Step::Qr { url: "tg://login?token=x".into(), modules });
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == w::qr_title()) && said.iter().any(|t| t == w::qr_step2()), "{said:?}");
        assert!(hits.contains(&act(ConnectAction::Use(Way::Phone))) && hits.contains(&act(ConnectAction::Close)));
        let t = crate::ui::tests::theme();
        let (mut sel, mut draft, mut spots, mut rows) = Default::default();
        let body = crate::ui::brain_body(&mut a, crate::ui::tests::marks(&mut sel, &mut draft, &mut spots, &mut rows), (1100.0, 800.0), &t, crate::ui::Mode::Light, true, &mut crate::ui::tests::Mono);
        let ids: Vec<&str> = body.prims.iter().filter_map(|p| if let nova_paint::Prim::Plate { id, .. } = p { Some(id.as_str()) } else { None }).collect();
        let runs = ids.iter().filter(|id| id.contains("kc-qr-run")).count();
        assert_eq!(runs, 4, "one plate a run of dark modules (11·, ·1·, 1·1): {ids:?}");
    }

    #[test]
    fn a_short_window_scrolls_the_steps_to_their_buttons() {
        let mut a = with_sheet(Step::AppKeys);
        let t = crate::ui::tests::theme();
        let draw = |a: &mut BrainApp| {
            let (mut sel, mut draft, mut spots, mut rows) = Default::default();
            let marks = crate::ui::tests::marks(&mut sel, &mut draft, &mut spots, &mut rows);
            crate::ui::brain_body(a, marks, (1100.0, 420.0), &t, crate::ui::Mode::Light, true, &mut crate::ui::tests::Mono)
        };
        let next = |body: &crate::ui::Body| body.hits.iter().find(|h| h.action == act(ConnectAction::Next)).map(|h| h.rect);
        let first = draw(&mut a);
        assert!(next(&first).is_none_or(|r| r.y + r.h > 420.0), "below the window before scrolling");
        a.projects.kit.scroll = 10_000.0;
        let body = draw(&mut a);
        let scroll = a.projects.kit.scroll;
        assert!(scroll > 0.0 && scroll < 10_000.0, "kept within the steps: {scroll}");
        let r = next(&body).expect("«Дальше» drawn");
        assert!(r.y + r.h <= 420.0, "«Дальше» in view: {r:?}");
    }

    #[test]
    fn the_app_key_and_password_steps_hide_their_secrets() {
        let mut a = with_sheet(Step::AppKeys);
        a.projects.kit.form.draft(Field::TgApiHash).type_text("abcdef0123");
        a.projects.kit.form.draft(Field::TgApiId).type_text("123456");
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t == "123456"), "the api_id is no secret");
        assert!(!said.iter().any(|t| t.contains("abcdef")), "the hash is dots: {said:?}");
        assert!(hits.contains(&act(ConnectAction::Site)) && hits.contains(&act(ConnectAction::Next)));
        let mut a = with_sheet(Step::Password { hint: "кот".into() });
        a.projects.kit.form.draft(Field::TgPassword).type_text("secret");
        a.projects.kit.connect.sheet.as_mut().unwrap().wrong = Some(("password".into(), "неверный пароль".into()));
        let (said, _) = texts(&mut a);
        assert!(!said.iter().any(|t| t.contains("secret")), "{said:?}");
        assert!(said.iter().any(|t| t == "неверный пароль") && said.iter().any(|t| t.contains("«кот»")), "{said:?}");
    }

    #[test]
    fn done_says_whom_and_what_agents_may() {
        let me = Account { name: "владелец".into(), username: "demo".into(), device: "demo-telegram · build-node".into() };
        let mut a = with_sheet(Step::Done(me));
        let policy = [("read", "allow"), ("send", "ask"), ("voice", "allow")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        a.projects.kit.connect.status = Some(Ok(Status { session: true, voice: true, policy, ..Status::default() }));
        let (said, hits) = texts(&mut a);
        for want in [w::done_title(), "владелец (@demo)", "устройство «demo-telegram · build-node»", w::level_allow(), w::level_ask()] {
            assert!(said.iter().any(|t| t == want), "{want}: {said:?}");
        }
        assert!(hits.contains(&act(ConnectAction::Close)));
    }
}
