// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What happened during a recording besides the pixels: the agent's
//! gestures, its marks and the steps of a scenario. `events.jsonl` in the
//! frames folder, one [`Event`] a line, on the recording's time; whoever
//! records (`nova-mcp`) appends to it while the compositor writes frames.

use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path};

/// The events of a frames folder.
pub const EVENTS: &str = "events.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A gesture of the agent's hands: a click, typing, a key.
    Action,
    /// The agent pointed at this moment: «here the error shows».
    Mark,
    /// A step of a scenario begins.
    Step,
}

impl Kind {
    /// How the timeline names it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Action => "действие",
            Kind::Mark => "метка",
            Kind::Step => "шаг",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Milliseconds from the start of the recording.
    pub t: u64,
    pub kind: Kind,
    pub label: String,
}

impl Event {
    /// One line of `events.jsonl`.
    pub fn line(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// Add `event` to the events of the frames folder `dir`.
pub fn append(dir: &Path, event: &Event) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(EVENTS))?;
    file.write_all(event.line().as_bytes())
}

/// The events of `dir` in time order; none when there is no file. Lines
/// that do not parse are skipped.
pub fn read(dir: &Path) -> Vec<Event> {
    std::fs::read_to_string(dir.join(EVENTS)).map(|text| parse(&text)).unwrap_or_default()
}

/// [`read`] on the text of an events file.
pub fn parse(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    events.sort_by_key(|e| e.t);
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_appended_and_read_back_in_time_order() {
        let dir = std::env::temp_dir().join(format!("nova-record-events-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(read(&dir).is_empty(), "no file, no events");
        append(&dir, &Event { t: 900, kind: Kind::Mark, label: "ошибка".into() }).unwrap();
        append(&dir, &Event { t: 300, kind: Kind::Action, label: "клик (10, 20)".into() }).unwrap();
        std::fs::OpenOptions::new().append(true).open(dir.join(EVENTS)).unwrap().write_all(b"{\"t\":5,\"ki").unwrap();
        let back = read(&dir);
        assert_eq!(back.iter().map(|e| (e.t, e.kind)).collect::<Vec<_>>(), [(300, Kind::Action), (900, Kind::Mark)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
