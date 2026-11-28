// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What NovaOS's voice lowers right now: the file `nova-voxd` keeps while
//! it holds other programs' streams lowered under its speech
//! (`$XDG_RUNTIME_DIR/nova-voxd-duck.json`, `docs/VOICE.md`), read as it
//! is. No file: nothing is lowered. The file is `nova-voxd`'s; this side
//! only reads it, takes what it knows of it and ignores the rest.

use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// The file's name in `$XDG_RUNTIME_DIR` (`nova-voxd`'s `Ducking::live`).
const FILE: &str = "nova-voxd-duck.json";

/// Volumes closer than this are the same: PipeWire keeps floats, and
/// `nova-voxd` compares by the same margin.
const CLOSE: f32 = 0.005;

/// One lowered stream as the file keeps it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Kept {
    /// What NovaOS set it to last: while the stream is still there, it is
    /// lowered by NovaOS; moved since, it is the user's.
    now: Vec<f32>,
    /// The step of a fade being set: a stream there is NovaOS's too.
    pending: Option<Vec<f32>>,
    /// Whose volume it shares in WirePlumber's memory:
    /// `Output/Audio:<property>:<value>`.
    app: String,
}

/// The lowered streams by `object.serial`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lowered(BTreeMap<u64, Kept>);

/// Where the file is in this session.
pub fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|dir| PathBuf::from(dir).join(FILE))
}

impl Lowered {
    /// The file as it is now; missing or unreadable (being written): nothing.
    pub fn read(path: Option<&Path>) -> Self {
        path.and_then(|p| std::fs::read(p).ok()).map_or_else(Self::default, |text| Self::parse(&text))
    }

    /// `{ "<serial>": { "original": [..], "now": [..], "app": ".." } }`.
    pub fn parse(text: &[u8]) -> Self {
        let Ok(map) = serde_json::from_slice::<BTreeMap<String, Value>>(text) else { return Self::default() };
        Self(
            map.into_iter()
                .filter_map(|(serial, kept)| Some((serial.parse().ok()?, serde_json::from_value(kept).ok()?)))
                .collect(),
        )
    }

    /// Whether NovaOS lowers the stream `serial` playing at `volumes` now:
    /// it is in the file and still at what was set. A stream the file does
    /// not name may be the next one of a lowered program, which WirePlumber
    /// starts at the program's lowered volume: it is, when a stream of the
    /// file is gone (`live` says which are there), its program is this
    /// stream's (`prop` reads the stream's properties) and the volumes agree.
    pub fn lowers(&self, serial: u64, volumes: &[f32], prop: impl Fn(&str) -> Option<String>, live: impl Fn(u64) -> bool) -> bool {
        if let Some(k) = self.0.get(&serial) {
            return same(&k.now, volumes) || k.pending.as_deref().is_some_and(|p| same(p, volumes));
        }
        self.0.iter().any(|(s, k)| !live(*s) && same(&k.now, volumes) && of_app(&k.app, &prop))
    }
}

/// `app` is `Output/Audio:<property>:<value>` and the stream has that property at that value.
fn of_app(app: &str, prop: impl Fn(&str) -> Option<String>) -> bool {
    let Some(rest) = app.strip_prefix("Output/Audio:") else { return false };
    let Some((key, value)) = rest.split_once(':') else { return false };
    !value.is_empty() && prop(key).as_deref() == Some(value)
}

fn same(a: &[f32], b: &[f32]) -> bool {
    !a.is_empty() && a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= CLOSE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_NOW: &str = r#"{"57": {"original": [1.0, 1.0], "now": [0.2, 0.2], "app": "Output/Audio:application.name:Google Chrome"},
        "60": {"original": [0.5], "now": [0.1]}, "x": {"now": [0.3]}, "61": "broken"}"#;

    fn chrome(key: &str) -> Option<String> {
        (key == "application.name").then(|| "Google Chrome".to_string())
    }

    #[test]
    fn a_stream_at_what_the_voice_set_is_lowered() {
        let l = Lowered::parse(FILE_NOW.as_bytes());
        let live = |s: u64| s == 57 || s == 60;
        assert!(l.lowers(57, &[0.2, 0.2], chrome, live));
        assert!(l.lowers(57, &[0.203, 0.2], chrome, live), "PipeWire's floats");
        assert!(!l.lowers(57, &[0.6, 0.6], chrome, live), "the user moved it: theirs");
        assert!(l.lowers(60, &[0.1], |_| None, live), "no program named");
        assert!(!l.lowers(70, &[0.2, 0.2], chrome, live), "a stream of its own, its program's stream still there");
    }

    #[test]
    fn a_stream_at_the_step_being_set_is_lowered() {
        let l = Lowered::parse(br#"{"57": {"original": [1.0], "now": [0.6], "pending": [0.4], "id": 40}}"#);
        assert!(l.lowers(57, &[0.4], |_| None, |_| true));
        assert!(l.lowers(57, &[0.6], |_| None, |_| true));
        assert!(!l.lowers(57, &[0.9], |_| None, |_| true));
    }

    #[test]
    fn the_next_stream_of_a_lowered_program_is_lowered_too() {
        let l = Lowered::parse(FILE_NOW.as_bytes());
        let gone = |s: u64| s == 60;
        assert!(l.lowers(70, &[0.2, 0.2], chrome, gone), "Chrome's next video, started at the lowered volume");
        assert!(!l.lowers(70, &[1.0, 1.0], chrome, gone), "at full: not lowered");
        assert!(!l.lowers(70, &[0.2, 0.2], |k| (k == "application.name").then(|| "Firefox".to_string()), gone), "another program");
        assert!(!l.lowers(70, &[0.1], |_| None, gone), "no program to share");
    }

    #[test]
    fn no_file_nothing_lowered() {
        assert_eq!(Lowered::read(None), Lowered::default());
        assert_eq!(Lowered::read(Some(Path::new("/nonexistent/nova-voxd-duck.json"))), Lowered::default());
        assert_eq!(Lowered::parse(b"{\"57\": {\"now\": [0"), Lowered::default(), "caught mid-write");
        assert!(!Lowered::default().lowers(57, &[0.2], chrome, |_| false));
    }
}
