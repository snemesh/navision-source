// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настройки задачи»: the settings of the shown task of a dispatcher, at
//! the right of its chat as the system's Settings are drawn — groups on
//! plates, rows with pastel squircles, the value at the right with ›. At
//! the top the task's name and the switch that pauses it; then what each
//! run is told, the schedule (how often, the time, the hours), who does it
//! and where, where the result goes, its last runs, and «Удалить задачу».
//! A choice opens under its row; a change is the service's at once
//! ([`nova_brain::repeat`]). The pencil in the chat's header opens it.
//! A task run by GitHub events has a switch for each in place of the time
//! and the hours ([`events`]).

mod events;
pub(crate) mod head;
mod list;

use nova_brain::words::repeat as o;
use crate::words::repeat as w;
use super::{BrainAction, Own, Pane, Part, B};
use list::{Group, Value};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::layout::PaneId;
use nova_brain::repeat::{clock, days, everies, hours_said, output_said, runs_said, Pick, HOURS, TIMES};
use nova_brain::BrainApp;
use nova_brain::repeat::{Every, Hours, Output, Repeat};
use nova_paint::{Icon, Toggle};
use nova_theme::Color;

pub(super) struct Settings;

pub(crate) const ID: PaneId = PaneId("repeat");

const PAD: f32 = 16.0;
/// The runs listed at most.
const RUNS: usize = 6;
/// The lines of the task's words shown at most.
const TASK_LINES: usize = 6;

impl Pane for Settings {
    fn id(&self) -> PaneId {
        ID
    }
    fn title(&self) -> &'static str {
        w::task_settings()
    }
    fn icon(&self) -> Icon {
        Icon::Edit
    }
    fn listed(&self) -> bool {
        false
    }
    fn offset<'a>(&self, app: &'a mut BrainApp) -> Option<&'a mut f32> {
        Some(&mut app.repeat.offset)
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        b.hit(r, BrainAction::Pane(ID, String::new()));
        b.clip(Some(r));
        let from = b.out.len();
        let top = r.y - app.repeat.offset;
        let end = match app.shown_task() {
            Some(_) => body(b, app, RectF::new(r.x + PAD, top, r.w - 2.0 * PAD, r.h), m),
            None => {
                let st = b.ts(13.0, 400, b.text2());
                b.line(r.x + PAD, r.y + 12.0, 20.0, m.ellipsize(w::dispatcher_no_schedule(), r.w - 2.0 * PAD, &st), st);
                r.y
            }
        };
        // The scroll stops where the panel ends.
        let room = (end + app.repeat.offset - r.y + PAD - r.h).max(0.0);
        b.scrolled(Part::Pane(ID), from, r, room);
        b.clip(None);
        app.repeat.offset = app.repeat.offset.clamp(0.0, room);
    }
    fn act(&self, app: &mut BrainApp, what: &str) {
        act(app, what);
    }
    fn name(&self, app: &BrainApp, what: &str) -> String {
        name(app, what)
    }
    fn own(&self, app: &BrainApp, what: &str) -> Own {
        if what == "ran" || what.starts_with("ran:") {
            // A run in «Запуски»: words to read, not a button.
            return Own::Text;
        }
        // An event's switch: on while the task waits for it.
        let on = |i: &str| {
            let trigger = nova_brain::repeat::triggers().into_iter().nth(i.parse::<usize>().ok()?)?;
            Some(app.shown_repeat().is_some_and(|r| r.on.contains(&trigger)))
        };
        what.strip_prefix("on:").and_then(on).map_or(Own::Button, Own::Switch)
    }
}

/// What a press in the panel or on the header's chips does: «pause»,
/// «resume», «run», «delete», «pick:every», «every:2», «day:4», «at:3», «hours:1»,
/// «save:2» (an index into the choices offered).
pub(crate) fn act(app: &mut BrainApp, what: &str) {
    let (verb, n) = what.split_once(':').map_or((what, None), |(v, n)| (v, n.parse::<usize>().ok()));
    match (verb, n) {
        ("pause", _) => app.set_paused(true),
        ("resume", _) => app.set_paused(false),
        ("run", _) => app.run_repeat_now(),
        ("delete", _) => {
            if let Some(id) = app.shown_task().map(|s| s.id) {
                app.layout.close(ID);
                app.close(id);
            }
        }
        // The schedule's chip in the header: the panel, open or shut.
        ("chip", _) => app.layout.toggle(ID),
        // «Повторять» in the header: the panel, at its choice of how often.
        ("open", _) => {
            if !app.layout.is_open(ID) {
                app.layout.toggle(ID);
            }
            app.repeat.pick = Some(Pick::Every);
        }
        ("pick", _) => {
            let pick = match what {
                "pick:every" => Pick::Every,
                "pick:day" => Pick::Day,
                "pick:at" => Pick::At,
                "pick:hours" => Pick::Hours,
                _ => Pick::Save,
            };
            app.repeat_pick(pick);
        }
        ("every", Some(i)) => {
            if let Some((_, _, every)) = everies(app.shown_repeat()).get(i).cloned() {
                app.set_every(every);
            }
        }
        ("day", Some(i)) => {
            if i < days().len() {
                app.set_day(i as u8);
            }
        }
        ("at", Some(i)) => {
            if let Some(at) = TIMES.get(i) {
                app.set_at(*at);
            }
        }
        ("hours", Some(i)) => {
            if let Some(h) = HOURS.get(i) {
                app.set_hours(*h);
            }
        }
        ("save", Some(i)) => app.set_output(i),
        ("on", Some(i)) => app.toggle_trigger(i),
        // A new chat's «Повторять» (`menu::repeat`).
        ("new", Some(i)) => {
            let every = everies(None).get(i).and_then(|(_, _, e)| *e);
            app.set_new_repeat(every);
        }
        _ => app.repeat.pick = None,
    }
}

/// What a press is called, for the accessibility tree.
fn name(app: &BrainApp, what: &str) -> String {
    let repeat = app.shown_repeat();
    let (verb, n) = what.split_once(':').map_or((what, None), |(v, n)| (v, n.parse::<usize>().ok()));
    match (verb, n) {
        ("pause", _) => w::pause().into(),
        ("resume", _) => w::resume().into(),
        ("run", _) => w::run_now().into(),
        ("delete", _) => w::delete_task().into(),
        ("open", _) => w::repeat().into(),
        ("chip", _) => repeat.map_or_else(|| w::repeat().into(), head::chip),
        ("pick", _) => match what {
            "pick:every" => w::repeat().into(),
            "pick:day" => w::day().into(),
            "pick:at" => w::time().into(),
            "pick:hours" => w::hours().into(),
            _ => w::keep().into(),
        },
        ("every", Some(i)) => everies(repeat).get(i).map_or_else(String::new, |(t, ..)| t.to_string()),
        ("day", Some(i)) => days().get(i).map_or_else(String::new, |d| d.to_string()),
        ("at", Some(i)) => TIMES.get(i).map_or_else(String::new, |at| clock(*at)),
        ("hours", Some(i)) => HOURS.get(i).map_or_else(String::new, |h| hours_said(h.map(|(from, to)| Hours { from, to }))),
        ("new", Some(i)) => everies(None).get(i).map_or_else(String::new, |(t, ..)| t.to_string()),
        ("save", Some(i)) => [o::in_dialog(), o::append(), o::new_file()].get(i).map_or_else(String::new, |s| s.to_string()),
        ("on", Some(i)) => nova_brain::repeat::triggers().get(i).map_or_else(String::new, |t| t.said()),
        _ => w::task_settings().into(),
    }
}

fn press(what: impl Into<String>) -> BrainAction {
    BrainAction::Pane(ID, what.into())
}

/// The panel in the column `r` from its top; returns where it ends.
fn body(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) -> f32 {
    let Some(s) = app.shown_task() else { return r.y };
    let repeat = s.repeat.as_ref();
    let a = b.theme.accent.clone();
    let mut y = r.y + 14.0;
    // The task and its switch: on while it runs on its schedule.
    let ts = b.ts(15.0, 600, b.text1());
    let room = r.w - if repeat.is_some() { 64.0 } else { 0.0 };
    b.line(r.x + 2.0, y, 22.0, m.ellipsize(&nova_brain::title::shown(&s.title), room, &ts), ts);
    let kind = if s.parent.is_some() { w::dispatcher_task() } else { w::conversation() };
    let sub = match repeat {
        Some(r) if r.paused => w::kind_paused(kind),
        Some(_) => w::kind_repeats(kind),
        None => w::kind_once(kind),
    };
    let st = b.ts(12.0, 400, b.text2());
    b.line(r.x + 2.0, y + 22.0, 18.0, m.ellipsize(&sub, room, &st), st);
    if let Some(rep) = repeat {
        let (id, ground) = (b.id("rp-switch"), b.ground());
        let (x, ty) = (r.x + r.w - 52.0, y + 8.0);
        b.out.extend(Toggle::new(!rep.paused).prims(&id, x, ty, b.theme.accent.chosen, Color::WHITE, &ground));
        b.hit(RectF::new(x - 4.0, ty - 4.0, 60.0, 36.0), press(if rep.paused { "resume" } else { "pause" }));
    }
    y += 52.0;

    // What each run is told.
    let words = repeat.map_or_else(|| s.title.clone(), |r| r.prompt.clone());
    y = list::words(b, w::assignment(), &words, TASK_LINES, RectF::new(r.x, y, r.w, 0.0), m);

    let mut g = Group::new(b, w::schedule(), r.x, y, r.w);
    let every_said = repeat.map_or_else(|| nova_brain::words::repeat::no_repeat().to_string(), |r| r.every.said());
    g.row(b, "rp-every", Icon::Restart, a.sky, w::repeat(), Value::More(every_said), press("pick:every"), app.repeat.pick == Some(Pick::Every), m);
    if app.repeat.pick == Some(Pick::Every) {
        for (i, (text, sub, every)) in everies(repeat).into_iter().enumerate() {
            let on = repeat.map(|r| r.every) == every || (every.is_none() && repeat.is_none());
            let (icon, pastel) = badge(every);
            let colors = pastel.of(&a);
            g.choice(b, icon, colors, text, &sub, on, press(format!("every:{i}")), m);
        }
    }
    // A weekly one: on which day.
    if let Some(Every::Week { day, .. }) = repeat.map(|r| r.every) {
        let names = days().map(String::from);
        let said = names.get(usize::from(day % 7)).cloned().unwrap_or_default();
        g.row(b, "rp-day", Icon::List, a.mint, w::day(), Value::More(said), press("pick:day"), app.repeat.pick == Some(Pick::Day), m);
        if app.repeat.pick == Some(Pick::Day) {
            g.times(b, &names, Some(usize::from(day % 7)), |i| press(format!("day:{i}")), m);
        }
    }
    if let Some(at) = repeat.and_then(|r| r.every.at()) {
        g.row(b, "rp-at", Icon::Sun, a.peach, w::time(), Value::More(clock(at)), press("pick:at"), app.repeat.pick == Some(Pick::At), m);
        if app.repeat.pick == Some(Pick::At) {
            g.times(b, &TIMES.map(clock), TIMES.iter().position(|t| *t == at), |i| press(format!("at:{i}")), m);
        }
    }
    let by_event = repeat.filter(|r| r.every == Every::Event);
    if let Some(rep) = by_event {
        events::rows(&mut g, b, rep, m);
    }
    if let Some(rep) = repeat.filter(|r| r.every.at().is_none() && r.every != Every::Event) {
        g.row(b, "rp-hours", Icon::Moon, a.slate, w::hours(), Value::More(hours_said(rep.hours)), press("pick:hours"), app.repeat.pick == Some(Pick::Hours), m);
        if app.repeat.pick == Some(Pick::Hours) {
            for (i, h) in HOURS.iter().enumerate() {
                let hours = h.map(|(from, to)| Hours { from, to });
                let on = rep.hours == hours;
                g.choice(b, Icon::Clock, a.slate, &hours_said(hours), "", on, press(format!("hours:{i}")), m);
            }
        }
    }
    let note = match by_event {
        // Every switch off: it waits for nothing, and says so.
        Some(rep) if rep.on.is_empty() => w::events_none(),
        Some(_) => w::events_note(),
        None => w::skip_note(),
    };
    y = g.end(b, &[note], m);

    let mut g = Group::new(b, w::who_where(), r.x, y, r.w);
    g.row(b, "rp-who", Icon::Spark, a.focus_on, w::who(), Value::Plain(app.runs_on()), BrainAction::Pane(ID, String::new()), false, m);
    g.row(b, "rp-cwd", Icon::Folder, a.mint, w::folder(), Value::Plain(nova_paths::xdg::tilde(&s.cwd)), BrainAction::Pane(ID, String::new()), false, m);
    y = g.end(b, &[], m);

    if let Some(rep) = repeat {
        y = result(b, app, rep, &a, RectF::new(r.x, y, r.w, 0.0), m);
        y = runs(b, rep, RectF::new(r.x, y, r.w, 0.0), m);
    }

    let mut g = Group::new(b, "", r.x, y, r.w);
    g.danger(b, w::delete_task(), press("delete"), m);
    g.end(b, &[w::delete_note()], m)
}

/// «Результат»: where it goes besides the chat, and the file or folder.
fn result(b: &mut B, app: &BrainApp, rep: &Repeat, a: &nova_theme::Accent, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(b, w::result(), r.x, r.y, r.w);
    let open = app.repeat.pick == Some(Pick::Save);
    g.row(b, "rp-save", Icon::File, a.sky, w::keep(), Value::More(output_said(&rep.output).into()), press("pick:save"), open, m);
    if open {
        let kinds = [(Icon::Edit, a.slate, o::in_dialog()), (Icon::File, a.sky, o::append()), (Icon::Folder, a.mint, o::new_file())];
        let now = match rep.output {
            Output::Dialog => 0,
            Output::Append { .. } => 1,
            Output::NewFile { .. } => 2,
        };
        for (i, (icon, colors, text)) in kinds.into_iter().enumerate() {
            g.choice(b, icon, colors, text, "", i == now, press(format!("save:{i}")), m);
        }
    }
    match &rep.output {
        Output::Dialog => {}
        Output::Append { path } => g.row(b, "rp-file", Icon::File, a.peach, w::file(), Value::Plain(nova_paths::xdg::tilde(path)), BrainAction::Pane(ID, String::new()), false, m),
        Output::NewFile { dir } => g.row(b, "rp-dir", Icon::Folder, a.peach, w::results_folder(), Value::Plain(nova_paths::xdg::tilde(dir)), BrainAction::Pane(ID, String::new()), false, m),
    }
    let note = match rep.output {
        Output::Dialog => w::result_in_chat(),
        _ => w::result_also_here(),
    };
    g.end(b, &[note], m)
}

/// «Запуски»: the last ones, newest first.
fn runs(b: &mut B, rep: &Repeat, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(b, w::runs(), r.x, r.y, r.w);
    let c = super::super::sidebar::clock();
    let now = c.now_ms + c.offset_s * 1000;
    let said = runs_said(rep, now, c.now_ms);
    if said.is_empty() {
        g.text(b, w::never_ran(), "", press("ran"), m);
    }
    for (i, (when, how)) in said.into_iter().take(RUNS).enumerate() {
        g.text(b, &when, &how, press(format!("ran:{i}")), m);
    }
    g.end(b, &[], m)
}

/// A pastel gradient of the theme's (`design/tokens.json`), named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pastel {
    Sky,
    Peach,
    Mint,
    Slate,
    Violet,
}

impl Pastel {
    pub(crate) fn of(self, a: &nova_theme::Accent) -> [Color; 2] {
        match self {
            Pastel::Sky => a.sky,
            Pastel::Peach => a.peach,
            Pastel::Mint => a.mint,
            Pastel::Slate => a.slate,
            Pastel::Violet => a.focus_on,
        }
    }
}

/// The squircle of a choice of how often.
pub(crate) fn badge(every: Option<Every>) -> (Icon, Pastel) {
    match every {
        None => (Icon::Close, Pastel::Slate),
        Some(Every::Hour | Every::Hours { .. }) => (Icon::Clock, Pastel::Sky),
        Some(Every::Day { .. }) => (Icon::Sun, Pastel::Peach),
        Some(Every::Weekdays { .. }) => (Icon::Briefcase, Pastel::Mint),
        Some(Every::Week { .. }) => (Icon::List, Pastel::Mint),
        Some(Every::Loop) => (Icon::Restart, Pastel::Violet),
        Some(Every::Event) => (Icon::Bolt, Pastel::Peach),
        Some(Every::Unknown) => (Icon::Clock, Pastel::Slate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;

    fn app() -> BrainApp {
        let mut a = crate::ui::tests::app();
        let mut s: nova_brain::SessionInfo = serde_json::from_value(serde_json::json!({ "id": 7, "provider": "claude", "cwd": "/home/u/p", "state": "idle", "title": "Искать баги" })).unwrap();
        s.parent = Some(1);
        s.role = Role::Chat;
        s.repeat = Some(Repeat::new(Every::Hour, "Найди баги."));
        a.sessions = vec![s];
        a.current = Some(7);
        a
    }

    #[test]
    fn presses_in_the_panel_change_the_schedule() {
        let mut a = app();
        act(&mut a, "pick:every");
        assert_eq!(a.repeat.pick, Some(Pick::Every));
        act(&mut a, "every:2");
        assert_eq!((a.shown_repeat().unwrap().every, a.repeat.pick), (Every::Day { at: 9 * 60 }, None));
        act(&mut a, "at:0");
        assert_eq!(a.shown_repeat().unwrap().every, Every::Day { at: 180 });
        act(&mut a, "pause");
        assert!(a.shown_repeat().unwrap().paused);
        act(&mut a, "save:2");
        assert!(matches!(a.shown_repeat().unwrap().output, Output::NewFile { .. }));
        assert_eq!(name(&a, "every:4"), "Раз в неделю");
        assert_eq!(name(&a, "every:5"), "Без остановки");
        act(&mut a, "every:0");
        assert!(a.shown_repeat().is_none());
    }

    #[test]
    fn the_panel_beside_a_task_offers_its_choices() {
        use crate::ui::tests::{marks, theme, Mono};
        use crate::ui::{brain_body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
        let t = theme();
        let mut a = app();
        a.layout.toggle(ID);
        a.repeat_pick(Pick::Every);
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1400.0, 900.0), &t, Mode::Light, true, &mut Mono);
        let has = |what: &str| body.hits.iter().any(|h| h.action == BrainAction::Pane(ID, what.into()));
        for what in ["pause", "pick:every", "every:0", "every:5", "pick:hours", "pick:save"] {
            assert!(has(what), "{what}");
        }
        assert!(!has("pick:at"), "an hourly task has no time of day");
        assert!(!has("pick:day"), "nor a day of the week");
    }

    /// #959: in a tile 420 px wide «Повторять» was drawn from 11 px left of the window.
    #[test]
    fn the_headers_chips_stay_inside_a_narrow_window() {
        use crate::ui::tests::{marks, theme, Mono};
        use crate::ui::{brain_body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
        let t = theme();
        for (repeats, wide) in [(false, 420.0), (true, 420.0), (false, 1400.0)] {
            let mut a = app();
            a.sessions[0].parent = None;
            if !repeats {
                a.sessions[0].repeat = None;
            }
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (wide, 934.0), &t, Mode::Light, true, &mut Mono);
            let out: Vec<_> = body.hits.iter().filter(|h| h.rect.x < 0.0 || h.rect.x + h.rect.w > wide).map(|h| (h.rect, h.action.clone())).collect();
            assert!(out.is_empty(), "past the window's edge at {wide} px: {out:?}");
            let chip = body.hits.iter().any(|h| matches!(&h.action, BrainAction::Pane(ID, what) if what == "open:every" || what == "chip"));
            assert!(wide < 1000.0 || chip, "a wide window has the schedule's chip");
        }
    }

    #[test]
    fn a_weekly_task_picks_its_day_in_the_panel() {
        use crate::ui::tests::{marks, theme, Mono};
        use crate::ui::{brain_body, DraftView, FieldSpots, Mode, Selection, TranscriptRows};
        let mut a = app();
        act(&mut a, "every:4");
        assert_eq!(a.shown_repeat().unwrap().every, Every::Week { day: 0, at: 9 * 60 });
        a.layout.toggle(ID);
        act(&mut a, "pick:day");
        assert_eq!((a.repeat.pick, name(&a, "pick:day").as_str(), name(&a, "day:4").as_str()), (Some(Pick::Day), "День", "Пт"));
        let t = theme();
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let body = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (1400.0, 900.0), &t, Mode::Light, true, &mut Mono);
        let has = |what: &str| body.hits.iter().any(|h| h.action == BrainAction::Pane(ID, what.into()));
        for what in ["pick:day", "day:0", "day:6", "pick:at"] {
            assert!(has(what), "{what}");
        }
        act(&mut a, "day:4");
        assert_eq!(a.shown_repeat().unwrap().said(), "По пятницам в 09:00");
    }
}
