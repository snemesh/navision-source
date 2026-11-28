// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The power menu under the top bar's power button.

use super::*;

/// Power menu geometry (prototype `#appMenu`: 340 wide, padding 10, rows 44).
mod pm {
    /// Wider than the prototype: «Перезапустить, когда агенты закончат» fits.
    pub const W: f32 = 360.0;
    pub const PAD: f32 = 10.0;
    pub const GAP: f32 = 8.0;
    pub const HEAD: f32 = 48.0;
    pub const AVATAR: f32 = 42.0;
    pub const ROW: f32 = 44.0;
    pub const MIC: f32 = 30.0;
    pub const CONFIRM: f32 = 134.0;
    /// The confirmation's third line: what else stops.
    pub const WARN: f32 = 16.0;
    pub const BUTTON: f32 = 40.0;
    pub const ERROR: f32 = 20.0;
}

/// Confirmation texts: question, two lines of consequences, button.
/// Where quitting restarts the desk (`quit_restarts`), quitting has its own.
pub(super) fn power_texts(action: PowerAction, quit_restarts: bool) -> (&'static str, [&'static str; 2], &'static str) {
    match action {
        PowerAction::ExitToConsole if quit_restarts => ("Перезапустить стол?", ["Окна программ закроются.", "Новый стол откроется сразу"], "Перезапустить"),
        PowerAction::RestartShell => ("Перезапустить NovaOS?", ["Окна программ закроются,", "терминалы откроются снова"], "Перезапустить"),
        PowerAction::RestartWhenIdle => ("Перезапустить после агентов?", ["Сам, как только ни один агент", "не работает. Можно отменить"], "Ждать агентов"),
        PowerAction::ExitToConsole => ("Выйти в терминал Ubuntu?", ["Окна программ закроются.", "Снова войти: команда novaos"], "Выйти"),
        PowerAction::Reboot => ("Перезагрузить компьютер?", ["Все программы закроются,", "несохранённое пропадёт"], "Перезагрузить"),
        PowerAction::PowerOff => ("Выключить компьютер?", ["Все программы закроются,", "несохранённое пропадёт"], "Выключить"),
    }
}

/// What a restart stops besides the windows: `n` of Claude Desktop's local
/// sessions; `None` for none.
pub fn local_claude_warning(n: usize) -> Option<String> {
    let word = nova_words::count(n, ["локальная сессия", "локальные сессии", "локальных сессий"]);
    let verb = nova_words::plural(n, ["остановится", "остановятся", "остановятся"]);
    (n > 0).then(|| format!("{word} Claude {verb}"))
}

/// What a restart starts again: the programs `names`; `None` for none.
pub fn reopen_line(names: &[String]) -> Option<String> {
    (!names.is_empty()).then(|| format!("Откроются снова: {}", names.join(", ")))
}

/// How a row's round icon looks: `.mic.vio` (NovaOS itself), `.mic.red`
/// (power off) or `.mic`.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Violet,
    Danger,
    Plain,
}

/// A row of the menu: what a click does, its icon, label, the smaller line
/// under it and a shortcut at its right.
struct Row {
    action: Action,
    icon: Icon,
    look: Look,
    label: String,
    sub: Option<String>,
    kbd: Option<&'static str>,
}

impl Row {
    fn new(action: Action, icon: Icon, look: Look, label: impl Into<String>) -> Self {
        Self { action, icon, look, label: label.into(), sub: None, kbd: None }
    }
}

/// The NovaOS group: restart now, restart after the agents (or call that
/// off while it waits), quit to the console (or restart the desk where
/// there is none).
fn shell_rows(v: &PowerView) -> Vec<Row> {
    let mut rows = Vec::new();
    if v.can_restart {
        let warning = local_claude_warning(v.local_claude);
        rows.push(Row { sub: warning, ..Row::new(Action::PickPower(PowerAction::RestartShell), Icon::Restart, Look::Violet, "Перезапустить NovaOS") });
        rows.push(match v.pending {
            Some(n) => {
                let (label, sub) = pending_words(n, v.pending_update);
                Row { sub: Some(sub.into()), ..Row::new(Action::CancelRestart, Icon::Clock, Look::Violet, label) }
            }
            None => {
                let sub = (v.working > 0).then(|| format!("Сейчас работают: {}", v.working));
                Row { sub, ..Row::new(Action::PickPower(PowerAction::RestartWhenIdle), Icon::Clock, Look::Plain, "Перезапустить, когда агенты закончат") }
            }
        });
    }
    let quit = if v.quit_restarts { "Перезапустить стол" } else { "Выйти в терминал" };
    rows.push(Row { kbd: Some("Ctrl Alt ⌫"), ..Row::new(Action::PickPower(PowerAction::ExitToConsole), Icon::LogOut, Look::Plain, quit) });
    rows
}

/// The waiting restart's row: what it waits for, and that a click calls
/// it off. An update's waits also for the user to leave the computer.
fn pending_words(working: usize, update: bool) -> (String, &'static str) {
    match (update, working) {
        (true, 0) => ("Обновление ждёт перезапуска".into(), "Когда вы отойдёте. Нажмите — отменить"),
        (true, n) => (format!("Обновление ждёт агентов ({n})"), "Потом — вашего ухода. Нажмите — отменить"),
        (false, 0) => ("Перезапуск вот-вот начнётся".into(), "Нажмите, чтобы отменить"),
        (false, n) => (format!("Перезапуск ждёт агентов ({n})"), "Нажмите, чтобы отменить"),
    }
}

fn computer_rows() -> Vec<Row> {
    vec![
        Row::new(Action::LockScreen, Icon::Lock, Look::Plain, "Заблокировать экран"),
        Row::new(Action::PickPower(PowerAction::Reboot), Icon::Restart, Look::Plain, "Перезагрузить компьютер"),
        Row::new(Action::PickPower(PowerAction::PowerOff), Icon::Power, Look::Danger, "Выключить компьютер"),
    ]
}

/// A line of the confirmation under its consequences: what else a restart
/// stops (`warn`), or what it opens again.
struct Note {
    text: String,
    warn: bool,
}

/// The confirmation's lines for `action` beyond its two: what a restart
/// stops besides the windows, and which programs open again.
fn confirm_notes(v: &PowerView, action: PowerAction) -> Vec<Note> {
    if !matches!(action, PowerAction::RestartShell | PowerAction::RestartWhenIdle) {
        return Vec::new();
    }
    let stops = local_claude_warning(v.local_claude).map(|text| Note { text, warn: true });
    let opens = reopen_line(v.reopen).map(|text| Note { text, warn: false });
    stops.into_iter().chain(opens).collect()
}

/// Menu under the power button: restart or leave NovaOS, reboot or power off.
pub(super) fn power_menu(c: &mut Ctx, v: &PowerView, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    // A click outside closes the menu, as in Settings.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::ClosePower });

    let group_h = |n: usize| 10.0 + n as f32 * pm::ROW + n.saturating_sub(1) as f32 * 2.0;
    let groups = [shell_rows(v), computer_rows()];
    let notes = v.confirm.map(|a| confirm_notes(v, a)).unwrap_or_default();
    let confirm_h = pm::CONFIRM + notes.len() as f32 * pm::WARN;
    let body = match v.confirm {
        Some(_) => confirm_h,
        None => group_h(groups[0].len()) + pm::GAP + group_h(groups[1].len()),
    };
    let error = if v.error.is_empty() { 0.0 } else { pm::GAP + pm::ERROR };
    let h = pm::PAD * 2.0 + pm::HEAD + pm::GAP + body + error;
    let inset = theme.shell.screen_inset;
    // Under the power button, wherever exclusive zones put the top bar.
    let z = c.input.zone;
    let w = pm::W.min(z.w - 2.0 * inset);
    let r = RectF::new(z.x + z.w - inset - w, z.y + theme.shell.top_bar_inset + theme.shell.top_bar_height + 8.0, w, h);
    c.frost_under("power", r, theme.radius.outer);
    c.shadows("power-shadow", r, theme.radius.outer, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("power", r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });

    // Head (`.mhead`): avatar with the first letter, name, login@host.
    let inner = r.w - 2.0 * pm::PAD;
    let (hx, hy) = (r.x + pm::PAD + 6.0, r.y + pm::PAD + 4.0);
    let avatar = RectF::new(hx, hy, pm::AVATAR, pm::AVATAR);
    let violet = c.violet();
    c.raised("power-avatar", avatar, c.gradient(pm::AVATAR / 2.0, violet), &c.glow(theme.glow.avatar, violet[1]));
    let letter: String = v.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
    let st = c.ts(17.0, 600, c.on_accent());
    let lw = m.text_width(&letter, &st);
    c.text((avatar.x + (pm::AVATAR - lw) / 2.0, avatar.y + (pm::AVATAR - 17.0 * 1.3) / 2.0), letter, st);
    let tx = avatar.x + pm::AVATAR + 12.0;
    let tmax = r.x + r.w - pm::PAD - 6.0 - tx;
    let name = c.ts(15.0, 600, c.text_color());
    c.text((tx, hy + 3.0), m.ellipsize(v.name, tmax, &name), name);
    let sub = c.ts(12.0, 400, c.text2());
    c.text((tx, hy + 3.0 + 20.0), m.ellipsize(v.account, tmax, &sub), sub);

    let mut y = r.y + pm::PAD + pm::HEAD + pm::GAP;
    let danger = theme.accent.danger;
    match v.confirm {
        Some(action) => {
            let g = RectF::new(r.x + pm::PAD, y, inner, confirm_h);
            c.raised("power-confirm", g, c.tile(theme.radius.inner), &c.tile_drops());
            let shell = matches!(action, PowerAction::RestartShell | PowerAction::RestartWhenIdle | PowerAction::ExitToConsole);
            let colors = if shell { violet } else { theme.accent.danger_soft };
            let icon = match action {
                PowerAction::RestartShell | PowerAction::Reboot => Icon::Restart,
                PowerAction::RestartWhenIdle => Icon::Clock,
                PowerAction::ExitToConsole => Icon::LogOut,
                PowerAction::PowerOff => Icon::Power,
            };
            let ic = RectF::new(g.x + 14.0, g.y + 14.0, pm::AVATAR, pm::AVATAR);
            c.raised("power-confirm-ic", ic, c.gradient(pm::AVATAR / 2.0, colors), &c.glow(theme.glow.button, colors[1]));
            c.icon(RectF::new(ic.x + 11.5, ic.y + 11.5, 19.0, 19.0), icon, c.on_accent());
            let (question, lines, button) = power_texts(action, v.quit_restarts);
            let qx = ic.x + pm::AVATAR + 12.0;
            let qmax = g.x + g.w - 14.0 - qx;
            let qs = c.ts(15.0, 600, c.text_color());
            c.text((qx, g.y + 14.0), m.ellipsize(question, qmax, &qs), qs);
            let ls = c.ts(12.0, 400, c.text2());
            for (i, line) in lines.iter().enumerate() {
                c.text((qx, g.y + 14.0 + 22.0 + i as f32 * 16.0), m.ellipsize(line, qmax, &ls), ls);
            }
            for (i, note) in notes.iter().enumerate() {
                let ws = if note.warn { c.ts(12.0, 500, danger) } else { c.ts(12.0, 500, c.text2()) };
                c.text((qx, g.y + 14.0 + 22.0 + (2 + i) as f32 * 16.0), m.ellipsize(&note.text, qmax, &ws), ws);
            }
            // Buttons: «Отмена» and the action itself, sized by their labels, at the right.
            let by = g.y + g.h - 14.0 - pm::BUTTON;
            c.button_row("power-btn", g.x + g.w - 14.0, by, Size::L, &[(Tint::Clear, "Отмена", Action::ClosePower), (Tint::Accent(colors[1]), button, Action::ConfirmPower)], m);
            y += g.h;
        }
        None => {
            for (gi, group) in groups.into_iter().enumerate() {
                let g = RectF::new(r.x + pm::PAD, y, inner, group_h(group.len()));
                c.raised(format!("power-group-{gi}"), g, c.tile(theme.radius.inner + 4.0), &c.tile_drops());
                for (i, row) in group.into_iter().enumerate() {
                    let rect = RectF::new(g.x + 5.0, g.y + 5.0 + i as f32 * (pm::ROW + 2.0), g.w - 10.0, pm::ROW);
                    power_row(c, format!("power-{gi}-{i}"), rect, row, m);
                }
                y += g.h + pm::GAP;
            }
            y -= pm::GAP;
        }
    }
    if !v.error.is_empty() {
        let st = c.ts(12.0, 500, danger);
        c.text((r.x + pm::PAD + 6.0, y + pm::GAP + (pm::ERROR - 12.0 * 1.3) / 2.0), m.ellipsize(v.error, inner - 12.0, &st), st);
    }
}

/// One row: its round icon, its label (and the line under it), its shortcut.
fn power_row(c: &mut Ctx, id: String, rect: RectF, row: Row, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let danger = theme.accent.danger;
    let mic = RectF::new(rect.x + 8.0, rect.y + (pm::ROW - pm::MIC) / 2.0, pm::MIC, pm::MIC);
    let (fg, text) = match row.look {
        Look::Violet => {
            let violet = c.violet();
            c.raised(id.clone(), mic, c.gradient(pm::MIC / 2.0, violet), &c.glow(theme.glow.button, violet[1]));
            (c.on_accent(), c.text_color())
        }
        Look::Danger => {
            c.plate(id.clone(), mic, PlateStyle::fill(pm::MIC / 2.0, danger.with_alpha(0.12), danger.with_alpha(0.12)));
            (danger, danger)
        }
        Look::Plain => {
            c.raised(id.clone(), mic, c.chip(pm::MIC / 2.0), &c.chip_drops());
            (c.text_color(), c.text_color())
        }
    };
    c.icon(RectF::new(mic.x + 7.5, mic.y + 7.5, 15.0, 15.0), row.icon, fg);
    let lx = mic.x + pm::MIC + 12.0;
    let kw = row.kbd.map_or(0.0, |k| kbd_width(c, k, m) + 8.0);
    let lmax = rect.x + rect.w - 8.0 - kw - lx;
    let st = c.ts(14.0, 400, text);
    match &row.sub {
        None => c.text((lx, rect.y + (pm::ROW - 14.0 * 1.3) / 2.0), m.ellipsize(&row.label, lmax, &st), st),
        Some(sub) => {
            let top = rect.y + (pm::ROW - 14.0 * 1.3 - 12.0 * 1.3) / 2.0;
            c.text((lx, top), m.ellipsize(&row.label, lmax, &st), st);
            let ss = c.ts(12.0, 400, c.text2());
            c.text((lx, top + 14.0 * 1.3), m.ellipsize(sub, lmax, &ss), ss);
        }
    }
    if let Some(k) = row.kbd {
        let kx = rect.x + rect.w - 8.0 - kbd_width(c, k, m);
        let dim = c.text2();
        kbd_in(c, format!("{id}-kbd"), kx, rect.y + (pm::ROW - Size::S.height()) / 2.0, k, dim, m);
    }
    c.hits.push(Hit { rect, action: row.action });
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn menu(v: PowerView) -> Scene {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.power = Some(v);
        build(&inp, &mut Mono)
    }

    fn view() -> PowerView<'static> {
        PowerView { name: "developer developer", account: "user@build-node", can_restart: true, ..Default::default() }
    }

    fn texts(s: &Scene) -> Vec<&str> {
        s.prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    fn row_of(s: &Scene, action: Action) -> Option<RectF> {
        s.hits.iter().find(|h| h.action == action).map(|h| h.rect)
    }

    #[test]
    fn a_restart_after_the_agents_sits_under_the_restart_now() {
        let s = menu(PowerView { working: 2, ..view() });
        let now = row_of(&s, Action::PickPower(PowerAction::RestartShell)).expect("restart now stays");
        let later = row_of(&s, Action::PickPower(PowerAction::RestartWhenIdle)).expect("restart after the agents");
        assert!(later.y > now.y && later.x == now.x, "right under it");
        assert!(texts(&s).iter().any(|t| t.starts_with("Перезапустить, когда")), "{:?}", texts(&s));
        assert!(texts(&s).contains(&"Сейчас работают: 2"));
        assert!(row_of(&s, Action::CancelRestart).is_none(), "nothing to call off");
        let alone = menu(PowerView { can_restart: false, ..view() });
        assert!(row_of(&alone, Action::PickPower(PowerAction::RestartWhenIdle)).is_none(), "no nova-session, no restart of either kind");
    }

    #[test]
    fn while_it_waits_the_row_says_so_and_calls_it_off() {
        let s = menu(PowerView { pending: Some(3), working: 3, ..view() });
        assert!(row_of(&s, Action::PickPower(PowerAction::RestartWhenIdle)).is_none());
        let cancel = row_of(&s, Action::CancelRestart).expect("the waiting restart can be called off");
        assert_eq!(s.hit_test(cancel.x + cancel.w / 2.0, cancel.y + cancel.h / 2.0), Some(&Action::CancelRestart));
        let t = texts(&s);
        assert!(t.contains(&"Перезапуск ждёт агентов (3)") && t.contains(&"Нажмите, чтобы отменить"), "{t:?}");
        assert!(row_of(&s, Action::PickPower(PowerAction::RestartShell)).is_some(), "restarting at once stays");
    }

    #[test]
    fn an_updates_restart_says_it_waits_for_the_user_to_leave() {
        let s = menu(PowerView { pending: Some(0), pending_update: true, ..view() });
        let t = texts(&s);
        assert!(t.contains(&"Обновление ждёт перезапуска") && t.contains(&"Когда вы отойдёте. Нажмите — отменить"), "{t:?}");
        assert!(row_of(&s, Action::CancelRestart).is_some() && row_of(&s, Action::PickPower(PowerAction::RestartShell)).is_some());
        let busy = texts(&menu(PowerView { pending: Some(2), pending_update: true, working: 2, ..view() })).join("|");
        assert!(busy.contains("Обновление ждёт агентов (2)") && busy.contains("Потом — вашего ухода. Нажмите — отменить"), "{busy}");
    }

    #[test]
    fn local_claude_sessions_are_warned_about() {
        let s = menu(PowerView { local_claude: 2, ..view() });
        assert!(texts(&s).contains(&"2 локальные сессии Claude остановятся"));
        let ask = menu(PowerView { local_claude: 1, confirm: Some(PowerAction::RestartWhenIdle), ..view() });
        let t = texts(&ask);
        assert!(t.contains(&"Перезапустить после агентов?") && t.contains(&"1 локальная сессия Claude остановится"), "{t:?}");
        let ok = row_of(&ask, Action::ConfirmPower).unwrap();
        let tile = ask.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "power-confirm" => Some(*rect), _ => None });
        if let Some(tile) = tile {
            assert!(ok.y + ok.h <= tile.y + tile.h, "the buttons stay inside with the third line");
        }
        let off = menu(PowerView { local_claude: 2, confirm: Some(PowerAction::PowerOff), ..view() });
        assert!(!texts(&off).iter().any(|t| t.contains("Claude")), "only restarts warn");
    }

    #[test]
    fn a_restart_says_which_programs_open_again() {
        let names = ["Браузер".to_owned(), "Текстовый редактор".to_owned()];
        let ask = menu(PowerView { local_claude: 1, reopen: &names, confirm: Some(PowerAction::RestartShell), ..view() });
        let t = texts(&ask);
        // A long list is cut to the menu's width.
        assert!(t.iter().any(|l| l.starts_with("Откроются снова: Браузер, ")) && t.contains(&"1 локальная сессия Claude остановится"), "{t:?}");
        assert_eq!(reopen_line(&names).as_deref(), Some("Откроются снова: Браузер, Текстовый редактор"));
        let ok = row_of(&ask, Action::ConfirmPower).unwrap();
        let tile = ask.prims.iter().find_map(|p| match p { Prim::Plate { id, rect, .. } if id == "power-confirm" => Some(*rect), _ => None });
        if let Some(tile) = tile {
            assert!(ok.y + ok.h <= tile.y + tile.h, "the buttons stay inside with both lines");
        }
        let off = menu(PowerView { reopen: &names, confirm: Some(PowerAction::PowerOff), ..view() });
        assert!(!texts(&off).iter().any(|t| t.starts_with("Откроются снова")), "only a restart opens them again");
        assert_eq!(reopen_line(&[]), None);
    }

    /// T65: where quitting starts the desk again for the one who connects
    /// next, the row says so; it still asks to confirm the same action.
    #[test]
    fn t65_where_quitting_restarts_the_row_restarts_the_desk() {
        let s = menu(PowerView { quit_restarts: true, ..view() });
        let row = row_of(&s, Action::PickPower(PowerAction::ExitToConsole)).expect("the row stays, with the same action");
        assert_eq!(s.hit_test(row.x + row.w / 2.0, row.y + row.h / 2.0), Some(&Action::PickPower(PowerAction::ExitToConsole)));
        let t = texts(&s);
        assert!(t.contains(&"Перезапустить стол"), "{t:?}");
        assert!(!t.iter().any(|l| l.contains("терминал")), "no console to quit to: {t:?}");
    }

    /// T65: its confirmation has its own words: no «команда novaos», no
    /// console, no Ubuntu; the button restarts.
    #[test]
    fn t65_where_quitting_restarts_the_confirmation_has_its_own_words() {
        let ask = menu(PowerView { quit_restarts: true, confirm: Some(PowerAction::ExitToConsole), ..view() });
        let t = texts(&ask);
        assert!(t.contains(&"Перезапустить стол?"), "{t:?}");
        for word in ["novaos", "терминал", "Ubuntu", "Выйти"] {
            assert!(!t.iter().any(|l| l.contains(word)), "«{word}» is not said: {t:?}");
        }
        assert!(t.contains(&"Перезапустить"), "the button: {t:?}");
        assert!(row_of(&ask, Action::ConfirmPower).is_some(), "it is confirmed as before");
    }

    /// T65, guard: where quitting leaves to the console, the row and its
    /// confirmation stay as they were.
    #[test]
    fn t65_where_quitting_leaves_to_the_console_nothing_changes() {
        let s = menu(view());
        assert!(texts(&s).contains(&"Выйти в терминал"), "{:?}", texts(&s));
        assert!(!texts(&s).contains(&"Перезапустить стол"));
        let ask = menu(PowerView { confirm: Some(PowerAction::ExitToConsole), ..view() });
        let t = texts(&ask);
        assert!(t.contains(&"Выйти в терминал Ubuntu?") && t.contains(&"Снова войти: команда novaos") && t.contains(&"Выйти"), "{t:?}");
    }

    #[test]
    fn the_warning_counts_in_russian() {
        assert_eq!(local_claude_warning(0), None);
        assert_eq!(local_claude_warning(1).as_deref(), Some("1 локальная сессия Claude остановится"));
        assert_eq!(local_claude_warning(2).as_deref(), Some("2 локальные сессии Claude остановятся"));
        assert_eq!(local_claude_warning(5).as_deref(), Some("5 локальных сессий Claude остановятся"));
        assert_eq!(local_claude_warning(12).as_deref(), Some("12 локальных сессий Claude остановятся"));
        assert_eq!(local_claude_warning(21).as_deref(), Some("21 локальная сессия Claude остановится"));
    }
}
