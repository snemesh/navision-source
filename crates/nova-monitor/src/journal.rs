// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system journal of the last day: errors and warnings, how many there
//! were each hour, and the latest ones. Read with `journalctl` (the user
//! sees the system journal through the `adm` group; without it, their own),
//! one run at a time on a thread of its own, so a slow journal never
//! holds up the rest of the sample.

use serde_json::Value;
use std::{process::Command, time::Duration};

/// How long `journalctl` may take. Why: it reads a day of the journal,
/// which takes well under a second on an SSD, seconds on a busy disk.
/// What it cuts: a run past it is killed, the log tile keeps what it had
/// and says when it last read the journal; the next refresh tries again.
pub const WAIT: Duration = Duration::from_secs(30);
/// The most entries read: past it the counts say «больше». A day of
/// warnings is a few hundred lines on a quiet machine.
pub const ENTRIES: usize = 3000;

/// Identifiers whose errors are noise for the user (udevd's rules for
/// devices that are not there): counted apart, hidden from the list.
const NOISY: &[&str] = &["systemd-udevd"];

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// µs since the epoch.
    pub time: u64,
    /// syslog priority: 3 an error, 4 a warning (0–2 worse).
    pub priority: u8,
    pub source: String,
    pub message: String,
}

impl Entry {
    pub fn error(&self) -> bool {
        self.priority <= 3
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Journal {
    /// The latest entries, newest first, noise left out.
    pub latest: Vec<Entry>,
    pub errors: usize,
    pub warnings: usize,
    /// Entries of [`NOISY`] sources, not in the counts above.
    pub hidden: usize,
    /// Errors in each of the last 24 hours, the current hour last.
    pub hours: [u32; 24],
    /// The read stopped at [`ENTRIES`]: the counts are at least these.
    pub more: bool,
}

/// MESSAGE is a string, or an array of bytes when it is not UTF-8.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(bytes) => Some(String::from_utf8_lossy(&bytes.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect::<Vec<_>>()).into_owned()),
        _ => None,
    }
}

/// `journalctl -o json` lines, read at `now_us`.
pub fn parse(out: &str, now_us: u64, keep: usize) -> Journal {
    let mut j = Journal::default();
    let mut all = Vec::new();
    for line in out.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let num = |k: &str| v.get(k).and_then(Value::as_str).and_then(|s| s.parse::<u64>().ok());
        let (Some(time), Some(priority)) = (num("__REALTIME_TIMESTAMP"), num("PRIORITY")) else { continue };
        let source = v.get("SYSLOG_IDENTIFIER").or_else(|| v.get("_COMM")).and_then(text).unwrap_or_else(|| "?".into());
        let message = v.get("MESSAGE").and_then(text).unwrap_or_default();
        all.push(Entry { time, priority: priority.min(7) as u8, source, message });
    }
    j.more = all.len() >= ENTRIES;
    for e in &all {
        if NOISY.contains(&e.source.as_str()) {
            j.hidden += 1;
            continue;
        }
        if e.error() {
            j.errors += 1;
            let hours_ago = now_us.saturating_sub(e.time) / 3_600_000_000;
            if let Some(slot) = 23usize.checked_sub(hours_ago as usize) {
                j.hours[slot] += 1;
            }
        } else if e.priority == 4 {
            j.warnings += 1;
        }
    }
    j.latest = all.into_iter().rev().filter(|e| !NOISY.contains(&e.source.as_str())).take(keep).collect();
    j
}

/// Read the last day of the journal (blocking: run it on its own thread).
pub fn read(keep: usize) -> Result<Journal, String> {
    let mut c = Command::new("journalctl");
    c.args(["--since=-24h", "-p", "warning", "-o", "json", "--no-pager", "-q"])
        .arg(format!("-n{ENTRIES}"))
        .arg("--output-fields=PRIORITY,SYSLOG_IDENTIFIER,_COMM,MESSAGE");
    let out = nova_child::probe::output(c, WAIT).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
    Ok(parse(&String::from_utf8_lossy(&out.stdout), now, keep))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_hours_and_hides_noise() {
        let h = 3_600_000_000u64;
        let now = 100 * h;
        let line = |t: u64, p: u8, id: &str, msg: &str| format!(r#"{{"__REALTIME_TIMESTAMP":"{t}","PRIORITY":"{p}","SYSLOG_IDENTIFIER":"{id}","MESSAGE":"{msg}"}}"#);
        let out = [
            line(now - 30 * h, 3, "kernel", "too old for the hours"),
            line(now - 5 * h, 3, "pipewire", "cannot connect to the session bus"),
            line(now - 10, 3, "systemd-udevd", "rule for a device that is not there"),
            line(now - 5, 4, "gnome-keyring-daemon", "already registered"),
            r#"{"__REALTIME_TIMESTAMP":"1","PRIORITY":"3","_COMM":"x","MESSAGE":[104,105]}"#.to_string(),
            "not json".to_string(),
        ]
        .join("\n");
        let j = parse(&out, now, 10);
        assert_eq!((j.errors, j.warnings, j.hidden), (3, 1, 1));
        assert_eq!(j.hours[23 - 5], 1, "pipewire's error five hours ago");
        assert_eq!(j.hours.iter().sum::<u32>(), 1, "older than a day: counted, not in the hours");
        assert_eq!(j.latest[0].source, "x", "newest first");
        assert_eq!(j.latest[0].message, "hi", "a message of bytes");
        assert!(j.latest.iter().all(|e| e.source != "systemd-udevd"));
    }
}
