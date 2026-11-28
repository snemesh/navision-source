// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menu of the limit chip: whose subscription, every window of its
//! limits known — the week first, then a model's week (Claude), or Codex's
//! week and five hours — each a bar with
//! how much is used and when it starts over, when they were read and
//! «Обновить». Opening it reads them anew (`nova_brain::limits`); while
//! that goes it says «Обновляю…», and why it failed when it did.

use super::{item, Line, Meter, Tone};
use crate::ui::{limit, BrainAction};
use nova_brain::words::limits as w;
use nova_brain::{limits::order, BrainApp, Limits};

pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let clock = crate::ui::sidebar::clock();
    lines_at(app, clock.now_ms, clock.offset_s)
}

/// The lines said at `now` (Unix ms), the local clock `offset_s` from UTC.
fn lines_at(app: &BrainApp, now: i64, offset_s: i64) -> Vec<Line> {
    let told = app.account_limits();
    let mut out = vec![Line::Caption(w::caption(&app.who_label()))];
    let plan = told.map(|t| capital(&t.plan)).filter(|p| !p.is_empty()).or_else(|| app.account().map(|a| a.plan).filter(|p| !p.is_empty()));
    let email = told.map(|t| t.account.rsplit(" · ").next().unwrap_or(&t.account).to_string()).filter(|e| !e.is_empty());
    let who: Vec<String> = email.into_iter().chain(plan.map(|p| w::plan(&p))).collect();
    if !who.is_empty() {
        out.push(Line::Quiet(who.join(" · ")));
    }
    let mut windows: Vec<&Limits> = told.map(|t| t.all()).unwrap_or_default();
    windows.sort_by_key(|l| order(&l.window));
    if windows.is_empty() {
        out.push(Line::Quiet(w::none_known().into()));
    }
    out.extend(windows.into_iter().map(|l| Line::Meter(meter(l, now, offset_s))));
    out.push(Line::Separator);
    if app.limits_reading() {
        // As wide as «Обновлено …» after it: the menu keeps its width.
        out.push(Line::Why(w::refreshing().into()));
        return out;
    }
    if let Some(err) = app.limits_error() {
        out.push(Line::Why(w::failed(err)));
    }
    // After a read that failed too: the windows above are as old as this says.
    if let Some(t) = told.filter(|t| t.seen > 0) {
        let at = t.fetched.max(t.seen);
        let ago = w::read_ago(now - at, || nova_brain::resume::moment(at / 1000, now, offset_s));
        out.push(Line::Why(if t.fetched > 0 { ago } else { w::heard(&ago) }));
    }
    out.push(item(w::refresh(), BrainAction::RefreshLimits, false));
    out
}

/// One window: its name and share over a bar, when it starts over under it.
fn meter(l: &Limits, now: i64, offset_s: i64) -> Meter {
    let over = l.resets_at.is_some_and(|at| at <= now / 1000);
    let used = if over { 0.0 } else { l.used_percent };
    let note = match l.resets_at {
        _ if over => w::started_over().into(),
        Some(at) if at > 0 => w::resets(&nova_brain::resume::moment(at, now, offset_s)),
        _ => String::new(),
    };
    let tone = match used {
        u if u >= limit::FULL => Tone::Full,
        u if u >= limit::WARN => Tone::Warn,
        _ => Tone::Calm,
    };
    Meter { part: used / 100.0, text: w::window(&l.window), value: format!("{used:.0}%"), note, tone }
}

/// «max» → «Max».
fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::AccountLimits;
    use nova_brain::{Autonomy, NewChat, Provider};

    fn app(limits: Vec<AccountLimits>) -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-limit-menu.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.limits = limits;
        a
    }

    fn window(name: &str, used: f32, resets_at: Option<i64>) -> Limits {
        Limits { used_percent: used, resets_at, window: name.into() }
    }

    /// 2027-01-15 08:00 UTC.
    const NOW: i64 = 1_800_000_000_000 - 1_800_000_000_000 % 86_400_000 + 8 * 3_600_000;

    fn read(fetched: i64) -> AccountLimits {
        let mut a = AccountLimits { current: true, ..AccountLimits::new(Provider::CLAUDE, "me@x.org".into()) };
        // Fable's week first, as `limits[]` may give it; the week started over.
        let windows = vec![window("seven_day:Fable", 92.0, None), window("seven_day", 71.0, Some(NOW / 1000 - 60))];
        a.take(nova_agent::usage::Fetched { plan: "max".into(), windows }, fetched);
        a
    }

    #[test]
    fn every_window_shows_its_share_and_when_it_starts_over() {
        let a = app(vec![read(NOW - 3 * 60_000)]);
        let lines = lines_at(&a, NOW, 0);
        assert_eq!(lines[0], Line::Caption("Лимиты · Claude".into()));
        assert_eq!(lines[1], Line::Quiet("me@x.org · подписка Max".into()));
        let meters: Vec<_> = lines.iter().filter_map(|l| if let Line::Meter(m) = l { Some((m.text.as_str(), m.value.as_str(), m.note.as_str(), m.tone)) } else { None }).collect();
        assert_eq!(
            meters,
            [("Неделя", "0%", "Окно обнулилось", Tone::Calm), ("Неделя · Fable", "92%", "", Tone::Full)],
            "the week of all models first; a window that started over is empty",
        );
        assert!(lines.contains(&Line::Why("Обновлено 3 мин назад".into())));
        assert_eq!(lines.last(), Some(&item("Обновить", BrainAction::RefreshLimits, false)));
    }

    #[test]
    fn limits_only_heard_from_a_chat_say_so() {
        let mut heard = AccountLimits { current: true, ..AccountLimits::new(Provider::CLAUDE, "max · me@x.org".into()) };
        heard.hear(window("seven_day", 4.0, None), NOW - 20 * 60_000);
        let lines = lines_at(&app(vec![heard]), NOW, 0);
        assert!(lines.contains(&Line::Quiet("me@x.org · подписка Max".into())), "{lines:?}");
        assert!(lines.contains(&Line::Why("Обновлено 20 мин назад · по словам чата".into())), "{lines:?}");
    }

    /// A read that failed (the CLI did not tell the limits) says why and
    /// still says how old the windows shown are: they are not passed off as
    /// fresh, and none is drawn as a zero that nobody told.
    #[test]
    fn a_failed_read_keeps_the_time_of_what_is_shown() {
        // The window's wake, as the read's thread gives it when its answer is in.
        let (woken, wake) = std::sync::mpsc::channel();
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let woke = move || {
            let _ = woken.send(());
        };
        let mut a = BrainApp::new("/nonexistent/nova-brain-limit-menu.sock".into(), chat, std::sync::Arc::new(woke));
        a.limits = vec![read(NOW - 3 * 3_600_000)];
        a.refresh_limits(); // nobody listens on the socket: the read fails
        while a.limits_reading() {
            // A wake for anything else of the window's is taken in too.
            wake.recv_timeout(std::time::Duration::from_secs(120)).expect("the read's answer never woke the window");
            a.pump();
        }
        assert!(a.limits_error().is_some(), "the read did not fail");
        let lines = lines_at(&a, NOW, 0);
        assert!(lines.iter().any(|l| matches!(l, Line::Why(w) if w.starts_with("Не удалось обновить: "))), "{lines:?}");
        assert!(lines.contains(&Line::Why("Обновлено 3 ч назад".into())), "{lines:?}");
        let none = app(Vec::new());
        assert!(!lines_at(&none, NOW, 0).iter().any(|l| matches!(l, Line::Meter(_))), "nothing known: no bar");
    }

    #[test]
    fn nothing_known_yet_says_so_and_offers_to_refresh() {
        let lines = lines_at(&app(Vec::new()), NOW, 0);
        assert!(lines.contains(&Line::Quiet("Лимиты ещё не известны".into())));
        assert_eq!(lines.last(), Some(&item("Обновить", BrainAction::RefreshLimits, false)));
    }
}
