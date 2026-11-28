// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A finished test session as people and programs read it: `report.md` in
//! the language Помощник speaks (goal, persona, time, actions, interruptions, misclicks and
//! notes with their pictures per step, the agent's conclusion) and
//! `steps.jsonl` (every event, one JSON object a line). Pure: a session in,
//! text out.
//!
//! Misclicks are the notes of kind `misclick` plus clicks the heuristic of
//! [`probable_misclicks`] finds.

use crate::words::report as w;
use super::{
    session::{Action, Kind, Outcome, Session},
    video::Video,
};
use serde_json::{json, Value};

/// A click followed by another click this soon…
pub const RECLICK_MS: u64 = 2000;
/// …this far away, in the same step, probably missed what it aimed at.
pub const RECLICK_PX: f64 = 40.0;

/// Indexes of clicks that probably missed: the next gesture of the same
/// step is a click again, starts within [`RECLICK_MS`] of this one's end,
/// more than [`RECLICK_PX`] away — a person who hit the wrong thing and
/// went for the right one. Clicks the user interrupted are not counted.
pub fn probable_misclicks(s: &Session) -> Vec<usize> {
    s.actions
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| {
            let (a, b) = (&pair[0], &pair[1]);
            let (Some(p), Some(q)) = (a.click_at(), b.click_at()) else { return false };
            a.step == b.step && a.outcome == Outcome::Completed && b.at_ms.saturating_sub(a.end_ms()) <= RECLICK_MS && (p.0 - q.0).hypot(p.1 - q.1) > RECLICK_PX
        })
        .map(|(i, _)| i)
        .collect()
}

/// `12 с`, `3 мин 05 с`, `1 ч 02 мин`; under ten seconds with a tenth.
pub fn human(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..10 => w::secs_tenth(s, ms % 1000 / 100),
        10..60 => w::secs(s),
        60..3600 => w::min_secs(s / 60, s % 60),
        _ => w::hours_min(s / 3600, s % 3600 / 60),
    }
}

/// `03:12` from the start (`1:03:12` past an hour).
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Text that stays inside one table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

/// A gesture in a few words.
pub(super) fn what(a: &Action) -> String {
    words(&a.tool, &a.args)
}

/// Tool `tool` of the hands called with `args`, in a few words.
pub fn words(tool: &str, args: &Value) -> String {
    let n = |k: &str| args[k].as_f64().map_or("?".into(), |v| format!("{}", v.round() as i64));
    let at = |x: &str, y: &str| format!("({}, {})", n(x), n(y));
    match tool {
        "click" => {
            let button = match args["button"].as_str() {
                Some("right") => w::right(),
                Some("middle") => w::middle(),
                _ => "",
            };
            let double = if args["count"].as_u64().unwrap_or(1) >= 2 { w::double() } else { "" };
            w::click(double, button, &at("x", "y"))
        }
        "pointer_move" => w::pointer(&at("x", "y")),
        "drag" => w::drag(&at("from_x", "from_y"), &at("to_x", "to_y")),
        "scroll" => w::wheel(&at("x", "y"), args["dy"].as_i64().unwrap_or(0), args["dx"].as_i64().unwrap_or(0)),
        "type_text" => w::typed(&shorten(args["text"].as_str().unwrap_or(""), 60)),
        "press_keys" => w::keys(args["combo"].as_str().unwrap_or("?")),
        "swipe" => w::swipe(args["fingers"].as_u64().unwrap_or(3), args["dx"].as_f64().unwrap_or(0.0)),
        other => other.to_string(),
    }
}

fn outcome(o: &Outcome) -> String {
    match o {
        Outcome::Completed => w::done().into(),
        Outcome::TookOver => w::took_over().into(),
        Outcome::Interrupted(why) => w::interrupted(why),
        Outcome::Failed(why) => w::failed(why),
    }
}

fn step_title(s: &Session, i: usize) -> String {
    match s.steps[i].name.as_str() {
        "" => w::before_first().into(),
        name => name.to_string(),
    }
}

/// `report.md` of a session (ended, or as of `now` ms when not).
pub fn markdown(s: &Session, now: u64) -> String {
    let end = s.duration(now);
    let guessed = probable_misclicks(s);
    let noted = |step: Option<usize>| s.notes.iter().filter(|n| n.kind == Kind::Misclick && step.is_none_or(|i| n.step == i)).count();
    let guessed_in = |i: usize| guessed.iter().filter(|&&a| s.actions[a].step == i).count();
    let mut md = format!("# {}\n\n| | |\n|---|---|\n", w::test(&cell(&s.plan.goal)));
    let mut row = |k: &str, v: &str| md.push_str(&format!("| {k} | {} |\n", cell(v)));
    row(w::persona(), s.plan.persona.as_deref().unwrap_or("—"));
    row(w::app(), s.plan.app.as_deref().unwrap_or("—"));
    row(w::start(), &s.started);
    row(w::duration(), &human(end));
    row(w::actions(), &s.actions.len().to_string());
    row(w::user_took_over(), &s.took_over().to_string());
    row(w::misclicks(), &w::misclicks_said(noted(None) + guessed.len(), noted(None), guessed.len()));
    row(w::notes(), &s.notes.len().to_string());
    let ending = s.ending.as_ref();
    if let Some(v) = ending.and_then(|e| e.verdict.as_deref()) {
        row(w::verdict(), v);
    }
    let video = s.video.as_ref();
    if let Some(v) = video {
        row(w::video(), &video_row(v));
    }
    if let Some(summary) = ending.and_then(|e| e.summary.as_deref()).filter(|t| !t.trim().is_empty()) {
        md.push_str(&format!("\n## {}\n\n{}\n", w::conclusion(), summary.trim()));
    }
    if let Some(v) = video.filter(|v| v.player.is_some()) {
        md.push_str(&video_section(v));
    }
    // A moment of the session, linked to it in the video when there is one.
    let link = |ms: u64| match video.and_then(|v| v.link(ms)) {
        Some(to) => format!("[{}]({to})", clock(ms)),
        None => clock(ms),
    };
    let watch = video.is_some_and(|v| v.player.is_some());
    // The opening step only when something happened in it.
    let shown: Vec<usize> = (0..s.steps.len()).filter(|&i| i > 0 || s.actions.iter().any(|a| a.step == 0) || s.notes.iter().any(|n| n.step == 0)).collect();
    let columns = [w::step(), w::time(), w::actions(), w::misclicks(), w::notes()];
    let (columns, rule) = if watch { ([&columns[..], &[w::video_col()]].concat(), "|---|---|---|---|---|---|") } else { (columns.to_vec(), "|---|---|---|---|---|") };
    md.push_str(&format!("\n## {}\n\n| {} |\n{rule}\n", w::steps(), columns.join(" | ")));
    for &i in &shown {
        let (a, b) = s.span(i, end);
        let acts = s.actions.iter().filter(|x| x.step == i).count();
        let notes = s.notes.iter().filter(|n| n.step == i).count();
        let seen = if watch { format!(" {} |", link(a)) } else { String::new() };
        md.push_str(&format!("| {} | {} | {acts} | {} | {notes} |{seen}\n", cell(&step_title(s, i)), human(b - a), noted(Some(i)) + guessed_in(i)));
    }
    for (n, &i) in shown.iter().enumerate() {
        let (a, b) = s.span(i, end);
        let seen = if watch { format!(" · ▶ {}", link(a)) } else { String::new() };
        md.push_str(&format!("\n### {}. {} · {}{seen}\n\n", n + 1, step_title(s, i), human(b - a)));
        let acts: Vec<(usize, &Action)> = s.actions.iter().enumerate().filter(|(_, x)| x.step == i).collect();
        if acts.is_empty() {
            md.push_str(&format!("{}\n", w::no_actions()));
        } else {
            md.push_str(&format!("| {} |\n|---|---|---|---|---|\n", [w::time(), w::action(), w::result(), w::took(), w::shot()].join(" | ")));
            for (k, act) in acts {
                let mut result = outcome(&act.outcome);
                if guessed.contains(&k) {
                    result.push_str(w::looks_missed());
                }
                let shot = act.shot.as_deref().map_or("—".into(), |f| format!("[{}]({f})", w::after()));
                md.push_str(&format!("| {} | {} | {} | {} | {shot} |\n", link(act.at_ms), cell(&what(act)), cell(&result), human(act.took_ms)));
            }
        }
        let notes: Vec<_> = s.notes.iter().filter(|x| x.step == i).collect();
        if !notes.is_empty() {
            md.push_str(&format!("\n{}\n\n", w::notes_head()));
            for note in notes {
                md.push_str(&format!("- **{}** ({}): {}\n", note.kind.label(), link(note.at_ms), note.text.replace('\n', " ")));
                if let Some(f) = &note.shot {
                    md.push_str(&format!("\n  ![{}]({f})\n\n", note.kind.label()));
                }
            }
        }
    }
    md.push_str(&format!("\n## {}\n\n![{}](before.png)\n\n![{}](after.png)\n", w::before_after(), w::before(), w::after_shot()));
    md.push_str(&format!("\n## {}\n\n{}\n", w::how_misclicks(), w::misclick_rule(RECLICK_MS / 1000, RECLICK_PX)));
    md
}

/// The video in a table cell: its player and animation, or why there is none.
fn video_row(v: &Video) -> String {
    let mut parts = Vec::new();
    if let Some(p) = &v.player {
        parts.push(format!("[{}]({p})", w::player()));
    }
    if let Some(a) = &v.apng {
        parts.push(format!("[{}]({a})", w::animation()));
    }
    if let Some(t) = &v.timeline {
        parts.push(format!("[{}]({t})", w::for_model()));
    }
    if parts.is_empty() {
        parts.push(w::none().into());
    } else {
        parts.push(w::FRAMES.count(usize::try_from(v.frames).unwrap_or(usize::MAX)));
    }
    if let Some(note) = &v.note {
        parts.push(note.clone());
    }
    parts.join(" · ")
}

fn video_section(v: &Video) -> String {
    let player = v.player.as_deref().unwrap_or_default();
    let mut md = format!("\n## {}\n\n{}\n", w::video(), w::open_player(player));
    if let Some(a) = &v.apng {
        md.push_str(&format!("\n{}\n", w::as_animation(a)));
    }
    if let Some(t) = &v.timeline {
        md.push_str(&format!("\n{}\n", w::timeline(t)));
    }
    md
}

/// `steps.jsonl`: the start, steps, actions, notes and the end, by time.
pub fn jsonl(s: &Session, now: u64) -> String {
    let mut events: Vec<(u64, u8, Value)> = vec![(0, 0, json!({ "type": "start", "started": s.started, "plan": s.plan }))];
    events.extend(s.steps.iter().enumerate().skip(1).map(|(i, st)| (st.at_ms, 1, json!({ "type": "step", "step": i, "name": st.name, "at_ms": st.at_ms }))));
    events.extend(s.actions.iter().map(|a| (a.at_ms, 2, with_type("action", a))));
    events.extend(s.notes.iter().map(|n| (n.at_ms, 3, with_type("note", n))));
    let end = s.duration(now);
    events.push((end, 4, json!({ "type": "finish", "at_ms": end, "ending": s.ending })));
    events.sort_by_key(|(at, order, _)| (*at, *order));
    events.into_iter().map(|(_, _, v)| format!("{v}\n")).collect()
}

fn with_type(kind: &str, item: &impl serde::Serialize) -> Value {
    let mut v = serde_json::to_value(item).unwrap_or_default();
    v["type"] = json!(kind);
    v
}

/// A few lines for the agent once the report is written.
pub fn brief(s: &Session, now: u64) -> String {
    let guessed = probable_misclicks(s).len();
    let noted = s.notes.iter().filter(|n| n.kind == Kind::Misclick).count();
    let bugs = s.notes.iter().filter(|n| n.kind == Kind::Bug).count();
    let named = s.steps.len() - 1;
    format!(
        "{named} step(s), {} action(s) in {}; misclicks {} (noted {noted}, by clicks {guessed}), taken over by the user {} time(s), {} note(s) ({bugs} bug(s)).",
        s.actions.len(),
        human(s.duration(now)),
        noted + guessed,
        s.took_over(),
        s.notes.len()
    )
}

#[cfg(test)]
mod tests {
    use super::super::session::{Capture, Plan};
    use super::*;

    fn session() -> Session {
        let plan = Plan { goal: "Оформить заказ".into(), persona: Some("Пенсионерка, первый раз".into()), app: Some("Магазин".into()), capture: Capture::EveryStep, video: true };
        let mut s = Session::new(plan, "2026-10-25 14:03:12".into());
        s.step("Открыть корзину", 1_000);
        // Missed (far, soon after), then the right one.
        s.act("click", &json!({ "x": 100, "y": 100 }), 500, Outcome::Completed, 3_000);
        s.act("click", &json!({ "x": 300, "y": 100 }), 500, Outcome::Completed, 4_000);
        s.actions[1].shot = Some("002-click.png".into());
        s.note(Kind::Hesitation, "Не сразу нашла корзину", Some((300.0, 100.0)), 4_500);
        s.notes[0].shot = Some("note-01-hesitation.png".into());
        s.step("Оплатить", 10_000);
        // Near: a second try at the same button, not a misclick.
        s.act("click", &json!({ "x": 500, "y": 500 }), 400, Outcome::Completed, 11_000);
        s.act("click", &json!({ "x": 510, "y": 505 }), 400, Outcome::Completed, 11_800);
        s.act("type_text", &json!({ "text": "4242 | 4242" }), 2_000, Outcome::TookOver, 15_000);
        s.note(Kind::Misclick, "Попала в рекламу", None, 15_500);
        s.end(75_000, Some("В целом понятно.".into()), Some("Можно выпускать".into()));
        s
    }

    #[test]
    fn misclicks_by_the_heuristic() {
        let mut s = session();
        assert_eq!(probable_misclicks(&s), vec![0]);
        // Too late for a reclick.
        s.actions[1].at_ms = s.actions[0].end_ms() + RECLICK_MS + 1;
        assert_eq!(probable_misclicks(&s), Vec::<usize>::new());
        // Across steps never.
        let mut s = session();
        s.actions[1].step = 2;
        assert!(probable_misclicks(&s).is_empty());
    }

    #[test]
    fn the_report_has_everything() {
        let md = markdown(&session(), 0);
        assert!(md.starts_with("# Тест: Оформить заказ\n"), "{md}");
        for part in [
            "| Персона | Пенсионерка, первый раз |",
            "| Длительность | 1 мин 15 с |",
            "| Действий | 5 |",
            "| Прервал пользователь | 1 |",
            "| Промахи | 2 (отметил агент: 1, по кликам: 1) |",
            "| Вердикт | Можно выпускать |",
            "## Вывод\n\nВ целом понятно.",
            "| Открыть корзину | 9,0 с | 2 | 1 | 1 |",
            "| Оплатить | 1 мин 05 с | 3 | 1 | 1 |",
            "### 1. Открыть корзину · 9,0 с",
            "| 00:02 | клик (100, 100) | готово, похоже на промах | 0,5 с | — |",
            "[после](002-click.png)",
            "- **Заминка** (00:04): Не сразу нашла корзину",
            "![Заминка](note-01-hesitation.png)",
            "ввод «4242 \\| 4242»",
            "прервал пользователь",
            "![До](before.png)",
        ] {
            assert!(md.contains(part), "missing {part:?} in\n{md}");
        }
        assert!(!md.contains("До первого шага"), "the empty opening step is left out");
    }

    #[test]
    fn the_report_speaks_the_language_chosen() {
        let md = nova_words::lang::with(nova_words::lang::Lang::En, || markdown(&session(), 0));
        for part in ["| Persona |", "## Steps\n\n| Step | Time | Actions | Misclicks | Notes |", "| click (100, 100) |", "## How misclicks are counted"] {
            assert!(md.contains(part), "missing {part:?} in\n{md}");
        }
    }

    #[test]
    fn steps_link_to_their_moment_in_the_video() {
        let mut s = session();
        s.video = Some(Video { offset_ms: 500, player: Some("player.html".into()), apng: Some("session.apng".into()), timeline: None, frames: 42, dropped: 0, duration_ms: 74_000, note: None });
        let md = markdown(&s, 0);
        for part in [
            "| Видео сеанса | [плеер](player.html) · [анимация](session.apng) · 42 кадра |",
            "## Видео сеанса\n\n[Открыть плеер](player.html)",
            "| Открыть корзину | 9,0 с | 2 | 1 | 1 | [00:01](player.html#t=0.5) |",
            "### 2. Оплатить · 1 мин 05 с · ▶ [00:10](player.html#t=9.5)",
            "| [00:02](player.html#t=2.0) | клик (100, 100) |",
            "- **Заминка** ([00:04](player.html#t=4.0)): Не сразу нашла корзину",
        ] {
            assert!(md.contains(part), "missing {part:?} in\n{md}");
        }
        s.video = Some(Video::none("the recording failed: no NovaOS".into()));
        let md = markdown(&s, 0);
        assert!(md.contains("| Видео сеанса | нет · the recording failed: no NovaOS |"), "{md}");
        assert!(!md.contains("player.html") && !md.contains("| Видео |"), "{md}");
    }

    #[test]
    fn the_opening_step_shows_when_used() {
        let mut s = Session::new(Plan { goal: "g".into(), persona: None, app: None, capture: Capture::OnNote, video: false }, String::new());
        s.act("press_keys", &json!({ "combo": "super" }), 100, Outcome::Failed("no NovaOS".into()), 500);
        let md = markdown(&s, 2_000);
        assert!(md.contains("### 1. До первого шага · 2,0 с"), "{md}");
        assert!(md.contains("ошибка: no NovaOS"), "{md}");
        assert!(!md.contains("Вердикт"));
    }

    #[test]
    fn jsonl_is_every_event_in_time_order() {
        let text = jsonl(&session(), 0);
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 1 + 2 + 5 + 2 + 1);
        let types: Vec<&str> = lines.iter().map(|l| l["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["start", "step", "action", "action", "note", "step", "action", "action", "action", "note", "finish"]);
        assert_eq!(lines[2]["args"]["x"], 100);
        assert_eq!(lines[10]["ending"]["verdict"], "Можно выпускать");
    }

    #[test]
    fn durations_read_like_a_person_says_them() {
        assert_eq!(human(400), "0,4 с");
        assert_eq!(human(12_300), "12 с");
        assert_eq!(human(185_000), "3 мин 05 с");
        assert_eq!(human(3_725_000), "1 ч 02 мин");
        assert_eq!(clock(65_000), "01:05");
        assert_eq!(clock(3_665_000), "1:01:05");
        assert_eq!(shorten("абвгд", 3), "абв…");
    }

    #[test]
    fn brief_counts() {
        let b = brief(&session(), 0);
        assert!(b.starts_with("2 step(s), 5 action(s) in 1 мин 15 с; misclicks 2 (noted 1, by clicks 1), taken over by the user 1 time(s), 2 note(s)"), "{b}");
    }
}
