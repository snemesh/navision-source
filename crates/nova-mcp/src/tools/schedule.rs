// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A repeat's schedule as the model says it to a tool ([`nova_agent::repeat`]):
//! `every`, `at`, `weekday`, `on`, `hours`, `prompt`, `save`, `path` and
//! `paused`, read over the repeat set before, so what a call leaves out
//! stays as it was. The dispatcher's `repeat_task` and a chat's own
//! `repeat_me` (`subtasks`) take the same arguments and read them here.

use super::Tool;
use nova_agent::{
    repeat::{Every, Hours, Output, Repeat},
    trigger::Trigger,
};
use serde_json::Value;

/// What `every` may be, for the description and errors.
const EVERY: &str = "hour, 2h … 23h (every so many hours), day, weekdays, week, loop (again as soon as a run ends), event (by GitHub events, see on) or off";

/// What `on` may name, for the description and errors.
const ON: &str = "ci_failed (CI failed on a push to the default branch), pull_opened (a pull request opened or ready for review), \
                  issue (any new issue) or issue:LABEL (an issue opened with LABEL or given it, e.g. issue:bug); several separated by commas";

/// What `save` may be.
const SAVE: &str = "Where the result goes besides the chat: dialog (only the chat), append (to the end of one file) \
                    or new_file (a new file in a folder each run).";

/// A time of day when `at` is left out.
const MORNING: u16 = 9 * 60;

/// Whether the call takes the repeat off (`every: off`).
pub fn off(args: &Value) -> bool {
    matches!(every_of(args).as_str(), "off" | "never" | "none")
}

/// The repeat the call sets over `had`, the one set before.
pub fn read(args: &Value, had: Option<Repeat>) -> Result<Repeat, String> {
    let every = every_of(args);
    let at = match args["at"].as_str() {
        Some(at) => Some(minute_of_day(at)?),
        None => had.as_ref().and_then(|r| r.every.at()),
    };
    let every = match every.as_str() {
        "" => match (had.as_ref().map(|r| r.every), args["at"].is_string()) {
            (Some(e), true) => with_at(e, at.unwrap_or(MORNING)),
            (Some(e), false) => e,
            (None, _) => return Err(format!("every is missing: {EVERY}")),
        },
        e => parse_every(e, at.unwrap_or(MORNING), &args["weekday"], had.as_ref().map(|r| r.every))?,
    };
    let prompt = match args["prompt"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => p.to_string(),
        None => had.as_ref().map(|r| r.prompt.clone()).ok_or("prompt is missing: what each run does, complete and self-contained")?,
    };
    let mut repeat = Repeat::new(every, prompt);
    repeat.on = match args["on"].as_str() {
        Some(on) => triggers(on)?,
        None => had.as_ref().map(|r| r.on.clone()).unwrap_or_default(),
    };
    if every != Every::Event {
        repeat.on.clear();
    } else if repeat.on.is_empty() {
        return Err(format!("on is missing for every event: {ON}"));
    }
    repeat.hours = match args["hours"].as_str().map(str::trim) {
        Some("" | "off" | "any") => None,
        Some(h) => Some(hours(h)?),
        None => had.as_ref().and_then(|r| r.hours),
    };
    repeat.paused = args["paused"].as_bool().unwrap_or_else(|| had.as_ref().is_some_and(|r| r.paused));
    repeat.output = match args["save"].as_str().map(|s| s.trim().to_lowercase()) {
        None => had.map(|r| r.output).unwrap_or_default(),
        Some(save) => output(&save, args["path"].as_str().map(str::trim).unwrap_or_default())?,
    };
    Ok(repeat)
}

/// What a tool says once `who` («Task 5», «This chat») repeats on
/// `repeat`; `by_hand`: its tool to run at once, which gets no event.
pub fn said(who: &str, repeat: &Repeat, by_hand: &str) -> String {
    let said = repeat.said();
    if repeat.paused {
        format!("{who} repeats {said}, paused now: no run until it is resumed (paused: false).")
    } else if repeat.every == Every::Event {
        format!(
            "{who} runs {said}: when GitHub says so for the repository of its folder, once per event, told the event as untrusted data. \
             Events reach this computer through its GitHub runner; a run by hand ({by_hand}) gets none."
        )
    } else {
        format!("{who} repeats: {said}. Each run is told its task again in the same chat; its news comes as «{}» messages.", nova_agent::words::updates())
    }
}

/// `tool` with the schedule's arguments; `prompt`: what the prompt is
/// when left out.
pub fn args(tool: Tool, prompt: &str) -> Tool {
    tool.optional("every", "string", &format!("How often: {EVERY}."))
        .optional("at", "string", "Time of day for day, weekdays and week, as HH:MM (24 h); 09:00 if never given.")
        .optional("weekday", "string", "For week: mon, tue, wed, thu, fri, sat or sun.")
        .optional("on", "string", &format!("For every event: what it runs by: {ON}."))
        .optional("hours", "string", "For hour and loop: only within these hours, as «9-18»; «off» for any time.")
        .optional("prompt", "string", prompt)
        .optional("save", "string", SAVE)
        .optional("path", "string", "For append: the file; for new_file: the folder (absolute or ~/…).")
        .optional("paused", "boolean", "true: no runs until resumed; false: runs again.")
}

fn every_of(args: &Value) -> String {
    args["every"].as_str().map(|e| e.trim().to_lowercase()).unwrap_or_default()
}

fn with_at(every: Every, at: u16) -> Every {
    match every {
        Every::Day { .. } => Every::Day { at },
        Every::Weekdays { .. } => Every::Weekdays { at },
        Every::Week { day, .. } => Every::Week { day, at },
        other => other,
    }
}

fn parse_every(every: &str, at: u16, weekday: &Value, had: Option<Every>) -> Result<Every, String> {
    if let Some(n) = every.strip_suffix('h').and_then(|n| n.trim().parse::<u8>().ok()) {
        return match n {
            1 => Ok(Every::Hour),
            2..=23 => Ok(Every::Hours { n }),
            _ => Err(format!("every so many hours is 2h … 23h, not {every}; a day is day")),
        };
    }
    Ok(match every {
        "hour" | "hourly" => Every::Hour,
        "day" | "daily" => Every::Day { at },
        "weekdays" => Every::Weekdays { at },
        "week" | "weekly" => {
            let day = match weekday.as_str() {
                Some(d) => day_of_week(d)?,
                None => match had {
                    Some(Every::Week { day, .. }) => day,
                    _ => return Err("weekday is missing for week: mon, tue, wed, thu, fri, sat or sun".into()),
                },
            };
            Every::Week { day, at }
        }
        "loop" => Every::Loop,
        "event" | "events" | "on_event" => Every::Event,
        other => return Err(format!("every must be {EVERY}, not {other}")),
    })
}

/// «03:00», «3», «9:30» → minutes of the day.
fn minute_of_day(at: &str) -> Result<u16, String> {
    let wrong = || format!("at must be a time of day as HH:MM, not {at}");
    let (h, m) = at.trim().split_once(':').unwrap_or((at.trim(), "0"));
    let (h, m): (u16, u16) = (h.trim().parse().map_err(|_| wrong())?, m.trim().parse().map_err(|_| wrong())?);
    if h > 23 || m > 59 {
        return Err(wrong());
    }
    Ok(h * 60 + m)
}

fn day_of_week(day: &str) -> Result<u8, String> {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let d = day.trim().to_lowercase();
    DAYS.iter().position(|n| d.starts_with(n)).map(|i| i as u8).ok_or_else(|| format!("weekday must be mon … sun, not {day}"))
}

/// «9-18» → hours 9 to 18.
fn hours(h: &str) -> Result<Hours, String> {
    let wrong = || format!("hours must be like 9-18, not {h}");
    let (from, to) = h.split_once('-').ok_or_else(wrong)?;
    let hour = |s: &str| s.trim().split(':').next().unwrap_or_default().parse::<u8>().ok().filter(|h| *h <= 24).ok_or_else(wrong);
    let (from, to) = (hour(from)?, hour(to)?);
    if from == to {
        return Err(wrong());
    }
    Ok(Hours { from: from % 24, to: to % 24 })
}

/// «ci_failed, issue:bug» → its triggers.
fn triggers(on: &str) -> Result<Vec<Trigger>, String> {
    let mut out = Vec::new();
    for word in on.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        let trigger = match word.to_lowercase().as_str() {
            "ci_failed" | "ci" => Trigger::CiFailed,
            "pull_opened" | "pr" | "pull_request" => Trigger::PullOpened,
            "issue" | "issues" => Trigger::Issue { label: None },
            w => match w.strip_prefix("issue:").map(str::trim).filter(|l| !l.is_empty()) {
                // The label as the user wrote it: GitHub's labels keep their case.
                Some(_) => Trigger::Issue { label: Some(word["issue:".len()..].trim().to_string()) },
                None => return Err(format!("on must name {ON}, not {word}")),
            },
        };
        if !out.contains(&trigger) {
            out.push(trigger);
        }
    }
    Ok(out)
}

fn output(save: &str, path: &str) -> Result<Output, String> {
    let path = || if path.is_empty() { Err(format!("path is missing for save {save}")) } else { Ok(path.to_string()) };
    Ok(match save {
        "dialog" | "chat" | "" => Output::Dialog,
        "append" | "file" => Output::Append { path: path()? },
        "new_file" | "folder" => Output::NewFile { dir: path()? },
        other => return Err(format!("save must be dialog, append or new_file, not {other}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_call_leaves_out_stays_as_it_was() {
        let mut had = Repeat::new(Every::Week { day: 4, at: 600 }, "Отчёт.");
        had.hours = Some(Hours { from: 9, to: 18 });
        let r = read(&json!({ "at": "7:15" }), Some(had.clone())).unwrap();
        assert_eq!((r.every, r.prompt.as_str(), r.hours), (Every::Week { day: 4, at: 435 }, "Отчёт.", had.hours));
        let r = read(&json!({ "every": "week" }), Some(had)).unwrap();
        assert_eq!(r.every, Every::Week { day: 4, at: 600 }, "the weekday and time kept");
        assert!(off(&json!({ "every": " Off " })) && !off(&json!({ "every": "day" })));
    }

    #[test]
    fn a_time_of_day_alone_keeps_the_rest_of_the_schedule() {
        assert_eq!(minute_of_day("3").unwrap(), 180);
        assert_eq!(parse_every("3h", 0, &Value::Null, None), Ok(Every::Hours { n: 3 }));
        assert_eq!(parse_every("1h", 0, &Value::Null, None), Ok(Every::Hour));
        assert!(parse_every("30h", 0, &Value::Null, None).is_err());
        assert_eq!(with_at(Every::Weekdays { at: 0 }, 600), Every::Weekdays { at: 600 });
        assert_eq!(hours("22-6").unwrap(), Hours { from: 22, to: 6 });
        assert!(hours("9").is_err());
    }
}
