// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which CLI session wrote a text first: the one that made a pull request
//! holds its link before any other, since `gh pr create` prints it the
//! moment it is made, and a session that only looks at it later writes it
//! later (`nova-agentd`'s `hub/returned`).
//!
//! Only files changed since `since` are read (a session that wrote the link
//! was alive after the pull request opened), each from its start up to the
//! first line that holds the text. The time of that line is its own
//! `timestamp`, else the last one before it (Claude Code writes some lines
//! without one). Reads whole files on the disk: callers keep it off threads
//! that must answer.

use super::{read, time, History, Past};
use std::{fs::File, path::Path, time::SystemTime};

impl History {
    /// The session whose file holds `needle` at the earliest time, of the
    /// files changed at `since` (unix ms) or later; `None` when none holds it.
    pub fn first_mention(&mut self, needle: &str, since: i64) -> Option<Past> {
        let mut best: Option<(i64, Past)> = None;
        for source in &mut self.sources {
            for path in source.list().files {
                let changed = std::fs::metadata(&path).and_then(|m| m.modified()).map_or(0, |t| time::ms(t.max(SystemTime::UNIX_EPOCH)));
                if changed < since {
                    continue;
                }
                let Some(at) = mentioned_at(&path, needle) else { continue };
                if best.as_ref().is_some_and(|(t, _)| *t <= at) {
                    continue;
                }
                if let Some(mut past) = source.read(&path) {
                    source.finish(&mut past);
                    best = Some((at, past));
                }
            }
        }
        best.map(|(_, past)| past)
    }
}

/// When `path` first holds `needle`: the time of that line (unix ms), or
/// `i64::MAX` when no line up to it says a time; `None` when it does not.
fn mentioned_at(path: &Path, needle: &str) -> Option<i64> {
    let file = File::open(path).ok()?;
    let mut last = None;
    for line in read::stream(file) {
        if let Some(t) = stamp(&line) {
            last = Some(t);
        }
        if holds(&line, needle) {
            return Some(last.unwrap_or(i64::MAX));
        }
    }
    None
}

/// `line` holds `needle` not as the start of a longer number: the link of
/// pull request 975 is not in that of 9750.
fn holds(line: &str, needle: &str) -> bool {
    line.match_indices(needle).any(|(at, _)| !line[at + needle.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// A JSON line's `"timestamp":"…"`, without reading the line whole: most
/// lines are long, and only this field is wanted.
fn stamp(line: &str) -> Option<i64> {
    const KEY: &str = "\"timestamp\":\"";
    let at = line.find(KEY)? + KEY.len();
    let rest = &line[at..];
    time::parse(&rest[..rest.find('"')?])
}

#[cfg(test)]
mod tests {
    use super::super::{HistorySource, Listing, Origin};
    use super::*;
    use crate::Provider;
    use std::path::PathBuf;

    struct Files(Vec<PathBuf>);

    impl HistorySource for Files {
        fn provider(&self) -> Provider {
            Provider::CLAUDE
        }
        fn list(&mut self) -> Listing {
            Listing { files: self.0.clone(), watch: Vec::new() }
        }
        fn read(&self, path: &Path) -> Option<Past> {
            let id = path.file_stem()?.to_str()?.to_string();
            let (cwd, title, origin) = ("/p".into(), String::new(), Origin::Terminal);
            Some(Past { provider: Provider::CLAUDE, id, cwd, title, started: 0, updated: 0, branch: None, origin, named: false, filed: None, gone: false })
        }
    }

    fn file(dir: &Path, name: &str, lines: &[&str]) -> PathBuf {
        let path = dir.join(format!("{name}.jsonl"));
        std::fs::write(&path, lines.join("\n")).unwrap();
        path
    }

    #[test]
    fn the_session_that_wrote_the_link_first_is_found() {
        let dir = std::env::temp_dir().join(format!("nova-mention-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = "https://github.com/snemesh/navision-source/pull/975";
        let maker = file(&dir, "maker", &[
            r#"{"type":"user","timestamp":"2026-11-10T20:59:00.000Z","message":"сделай PR"}"#,
            r#"{"type":"api-request-blob","message":"https://github.com/snemesh/navision-source/pull/975\n"}"#,
        ]);
        let reader = file(&dir, "reader", &[
            r#"{"type":"user","timestamp":"2026-11-10T22:00:00.000Z","message":"gh pr view https://github.com/snemesh/navision-source/pull/975"}"#,
        ]);
        let other = file(&dir, "other", &[r#"{"timestamp":"2026-11-10T20:00:00.000Z","message":"https://github.com/snemesh/navision-source/pull/9750"}"#]);
        let mut h = History::new(vec![Box::new(Files(vec![reader.clone(), other, maker.clone()]))]);
        assert_eq!(h.first_mention(url, 0).map(|p| p.id).as_deref(), Some("maker"), "printed when made, not 9750 nor a later look");
        let future = time::ms(SystemTime::now()) + 3_600_000;
        assert_eq!(h.first_mention(url, future), None, "no file changed since");
        assert_eq!(h.first_mention("https://github.com/snemesh/navision-source/pull/1", 0), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_line_says_its_time_and_one_without_takes_none() {
        assert_eq!(stamp(r#"{"a":1,"timestamp":"2026-11-10T21:00:00Z","b":2}"#), Some(1_794_344_400_000));
        assert_eq!(stamp(r#"{"timestamp":"never"}"#), None);
        assert_eq!(stamp(r#"{"timestamp":"2026-11-10"#), None, "cut");
        assert_eq!(stamp("{}"), None);
    }
}
