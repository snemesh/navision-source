// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A recording told for a model: the picked pictures and the events
//! between them in time order — `timeline.jsonl` for programs and
//! `timeline.md`, the same in words with the pictures linked, to hand a
//! model whole.

use super::{events::Event, pick::Reason};
use serde::Serialize;
use std::{fmt::Write as _, path::Path};

/// The timeline for programs.
pub const JSONL: &str = "timeline.jsonl";
/// The timeline in words.
pub const MARKDOWN: &str = "timeline.md";

/// A picked picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub t: u64,
    /// The file, relative to the timeline.
    pub image: String,
    pub reasons: Vec<Reason>,
    /// The share of the picture changed since the picture before.
    pub change: f64,
    /// The screen did not change since the picture taken at this time:
    /// `image` is that picture.
    pub same_as: Option<u64>,
}

/// What the timeline says first.
pub struct Header<'a> {
    pub title: &'a str,
    pub end_ms: u64,
    /// Frames in the recording.
    pub frames: usize,
    pub size: (u32, u32),
    /// Pictures written.
    pub images: usize,
    pub tokens: u64,
    /// While the screen keeps changing, a picture at least this often.
    pub every_ms: u64,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Line<'a> {
    Shot { t: u64, clock: String, image: &'a str, why: &'a [Reason], change: f64, #[serde(skip_serializing_if = "Option::is_none")] same_as: Option<u64> },
    Event { t: u64, clock: String, event: &'a str, label: &'a str },
}

/// Write both timelines into `dir`.
pub fn write(dir: &Path, header: &Header<'_>, shots: &[Shot], events: &[Event]) -> Result<(), String> {
    let rows = merged(shots, events);
    let mut jsonl = String::new();
    for row in &rows {
        let line = match row {
            Row::Shot(s) => Line::Shot { t: s.t, clock: clock(s.t), image: &s.image, why: &s.reasons, change: (s.change * 1000.0).round() / 1000.0, same_as: s.same_as },
            Row::Event(e) => Line::Event { t: e.t, clock: clock(e.t), event: e.kind.word(), label: &e.label },
        };
        jsonl.push_str(&serde_json::to_string(&line).unwrap_or_default());
        jsonl.push('\n');
    }
    let save = |name: &str, text: &str| std::fs::write(dir.join(name), text).map_err(|e| format!("{}: {e}", dir.join(name).display()));
    save(JSONL, &jsonl)?;
    save(MARKDOWN, &markdown(header, &rows))
}

enum Row<'a> {
    Shot(&'a Shot),
    Event(&'a Event),
}

/// Pictures and events by time; an event before the picture of its moment.
fn merged<'a>(shots: &'a [Shot], events: &'a [Event]) -> Vec<Row<'a>> {
    let mut rows: Vec<(u64, u8, Row<'a>)> = shots.iter().map(|s| (s.t, 1, Row::Shot(s))).chain(events.iter().map(|e| (e.t, 0, Row::Event(e)))).collect();
    rows.sort_by_key(|(t, order, _)| (*t, *order));
    rows.into_iter().map(|(.., row)| row).collect()
}

/// «раз в секунду», «раз в 2 с», «раз в 500 мс».
fn how_often(ms: u64) -> String {
    match ms {
        1000 => "раз в секунду".into(),
        ms if ms % 1000 == 0 => format!("раз в {} с", ms / 1000),
        ms => format!("раз в {ms} мс"),
    }
}

fn markdown(h: &Header<'_>, rows: &[Row<'_>]) -> String {
    let mut md = format!("# {}\n\n", h.title);
    let _ = writeln!(
        md,
        "Запись {}, кадров в ней {}. Здесь картинок: {} ({}×{}, около {} токенов), выбранных после действий, меток, смен экрана и {} при движении. Время от начала записи.\n",
        clock(h.end_ms),
        h.frames,
        h.images,
        h.size.0,
        h.size.1,
        h.tokens,
        how_often(h.every_ms)
    );
    for row in rows {
        match row {
            Row::Event(e) => {
                let _ = writeln!(md, "**{}** · {}: {}\n", clock(e.t), e.kind.word(), e.label);
            }
            Row::Shot(s) => {
                let why: Vec<&str> = s.reasons.iter().map(|r| r.word()).collect();
                match s.same_as {
                    Some(t) => {
                        let _ = writeln!(md, "**{}** · {} · экран почти тот же, что в {}\n", clock(s.t), why.join(", "), clock(t));
                    }
                    None => {
                        let change = if s.change >= 1.0 { String::new() } else { format!(" · изменилось {}% экрана", percent(s.change)) };
                        let _ = writeln!(md, "**{}** · {}{change}\n![{}]({})\n", clock(s.t), why.join(", "), clock(s.t), s.image);
                    }
                }
            }
        }
    }
    md
}

/// `01:02.3`: minutes, seconds and tenths.
pub fn clock(ms: u64) -> String {
    format!("{:02}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}

/// A share as a percent: whole ones, or one decimal below 10.
fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p < 10.0 { format!("{p:.1}") } else { format!("{p:.0}") }
}

#[cfg(test)]
mod tests {
    use super::super::events::Kind;
    use super::*;

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(0), "00:00.0");
        assert_eq!(clock(62_345), "01:02.3");
        assert_eq!((percent(0.053), percent(0.42)), ("5.3".to_string(), "42".to_string()));
        assert_eq!((how_often(1000), how_often(2000), how_often(500)), ("раз в секунду".into(), "раз в 2 с".into(), "раз в 500 мс".into()));
    }

    #[test]
    fn pictures_and_events_are_told_in_time_order() {
        let dir = std::env::temp_dir().join(format!("nova-record-timeline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = |t, image: &str, reasons: Vec<Reason>, change, same_as| Shot { t, image: image.into(), reasons, change, same_as };
        let shots = [shot(0, "llm/001.png", vec![Reason::Start], 1.0, None), shot(1300, "llm/002.png", vec![Reason::Action], 0.05, None), shot(4500, "llm/002.png", vec![Reason::Mark], 0.0, Some(1300))];
        let events = [Event { t: 1000, kind: Kind::Action, label: "клик (640, 400)".into() }, Event { t: 4500, kind: Kind::Mark, label: "кнопка не нажимается".into() }];
        let header = Header { title: "Запись экрана", end_ms: 6000, frames: 80, size: (1280, 720), images: 2, tokens: 2458, every_ms: 1000 };
        write(&dir, &header, &shots, &events).unwrap();
        let md = std::fs::read_to_string(dir.join(MARKDOWN)).unwrap();
        let order: Vec<usize> = ["**00:00.0** · начало\n![00:00.0](llm/001.png)", "**00:01.0** · действие: клик (640, 400)", "**00:01.3** · после действия · изменилось 5.0% экрана", "**00:04.5** · метка: кнопка", "**00:04.5** · метка · экран почти тот же, что в 00:01.3"]
            .iter()
            .map(|s| md.find(s).unwrap_or_else(|| panic!("{s} not in\n{md}")))
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{md}");
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(dir.join(JSONL)).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[2]["why"][0], "action");
        assert_eq!(lines[1]["event"], "действие");
        assert_eq!(lines[4]["same_as"], 1300);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
