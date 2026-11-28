// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the pins are kept: behind [`PinStore`], a JSON file next to
//! `settings.json` ([`JsonFile`]) on the desktop.

use super::book::Pin;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Keeps the pins.
pub trait PinStore {
    /// The pins kept; none when there are none or they cannot be read
    /// (what cannot be read is kept aside, the next save writes over it).
    fn load(&self) -> Vec<Pin>;
    /// Keeps `pins`, off the caller's thread.
    fn save(&self, pins: &[Pin]);
}

/// `$XDG_CONFIG_HOME/nova/pins.json`: `{"pins": [...]}`.
pub struct JsonFile {
    path: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    pins: Vec<Pin>,
}

impl JsonFile {
    pub fn new() -> Self {
        Self { path: crate::settings::Settings::path().with_file_name("pins.json") }
    }
}

impl PinStore for JsonFile {
    fn load(&self) -> Vec<Pin> {
        // A broken file is kept beside: the next pin writes over it.
        crate::fs::kept::load::<File>(&self.path, "pins").pins
    }

    fn save(&self, pins: &[Pin]) {
        let bytes = serde_json::to_vec_pretty(&File { pins: pins.to_vec() }).unwrap_or_default();
        crate::fs::disk::write(self.path.clone(), bytes, "pins");
    }
}

/// Pins kept in memory, for tests.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct Memory(pub std::rc::Rc<std::cell::RefCell<Vec<Pin>>>);

#[cfg(test)]
impl PinStore for Memory {
    fn load(&self) -> Vec<Pin> {
        self.0.borrow().clone()
    }
    fn save(&self, pins: &[Pin]) {
        *self.0.borrow_mut() = pins.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::super::book::Start;
    use super::*;

    fn read(text: &str) -> serde_json::Result<Vec<Pin>> {
        serde_json::from_str::<File>(text).map(|f| f.pins)
    }

    #[test]
    fn the_file_round_trips_and_a_broken_one_is_empty() {
        let pins = vec![Pin { app_id: "claude".into(), desk: 2, name: "Claude".into(), start: Start::Command("claude".into()) }];
        let text = serde_json::to_string(&File { pins: pins.clone() }).unwrap();
        assert_eq!(read(&text).unwrap(), pins);
        assert!(read("{\"pins\": 3}").is_err());
        assert!(read("{}").unwrap().is_empty());
    }

    #[test]
    fn a_broken_file_is_kept_beside_and_a_missing_one_is_none() {
        // A broken pins.json read as no pins, and the next pin saved over it.
        let dir = std::env::temp_dir().join(format!("nova-pins-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = JsonFile { path: dir.join("pins.json") };
        assert!(file.load().is_empty(), "no file yet");
        crate::fs::disk::flush();
        assert!(!dir.join("pins.json.broken").exists(), "a missing file is not broken");
        let text = b"{\"pins\": [{\"app_id\": \"\xfe\"";
        std::fs::write(&file.path, text).unwrap();
        assert!(file.load().is_empty());
        crate::fs::disk::flush();
        let kept = std::fs::read(dir.join("pins.json.broken"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept.ok().as_deref(), Some(&text[..]), "the user's pins are not kept beside");
    }
}
