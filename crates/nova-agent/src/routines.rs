// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Routines: the old scheduler's work («Дела», until 2026-10-31) as data —
//! a name, when it ran ([`When`]), where (an LLM profile or the
//! subscription), in which folder, and what to do: the task's text, or a
//! built-in one ([`BUILT_IN`]: hunting for bugs, sorting what the hunt
//! found). Kept in `$XDG_CONFIG_HOME/nova/routines.json`; `nova-agentd`
//! makes each one a repeating chat ([`crate::repeat`], its `hub/routines.rs`)
//! and moves the file aside. `docs/SYSTEM-BRAIN.md`, «Планировщик дел».

use crate::words::hunt as w;
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::{io, path::Path, path::PathBuf};

/// One routine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    /// Its name, unique: what the user and the list call it.
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
    pub when: When,
    /// The LLM profile it runs on; `None`: the subscription of `provider`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The CLI on the subscription; `None`: the first one. A profile's API
    /// decides its CLI instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    /// The folder it works in; empty: the home folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// What to do: the task's text, or the name of a built-in one.
    pub task: String,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

/// When a routine runs.
// serde: closed — the old routines file, which only older builds write
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// Every so many minutes, counted from the start of the last run.
    Every { minutes: u32 },
    /// Again as soon as the last run is over: work that never ends, for a
    /// server that costs nothing (a local model).
    Loop,
}

/// A built-in task: its name and its text, in the language spoken.
pub type BuiltIn = (&'static str, fn() -> &'static str);

/// Built-in tasks: a routine whose `task` is one of these names runs its text.
pub const BUILT_IN: [BuiltIn; 2] = [("bugs", w::bugs), ("triage", w::triage)];

/// Where the hunt keeps what it found (its text names the file itself, `words::hunt`).
pub const FINDINGS: &str = "~/.local/state/nova/bugs/findings.md";

impl Routine {
    /// What its task is told: the built-in text its `task` names, else the text.
    pub fn text(&self) -> &str {
        let word = self.task.trim();
        BUILT_IN.iter().find(|(name, _)| *name == word).map_or(word, |(_, text)| text())
    }

    /// The folder it works in: `~` is the home folder, as is none.
    pub fn dir(&self) -> PathBuf {
        if self.cwd.is_empty() {
            nova_paths::xdg::home()
        } else {
            nova_paths::xdg::expand_tilde(&self.cwd)
        }
    }

    /// The same with spaces trimmed.
    pub fn tidy(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.cwd = self.cwd.trim().to_string();
        self.task = self.task.trim().to_string();
        self.profile = self.profile.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        self
    }

    /// What is wrong with it, in words for the user.
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err(w::no_name().into());
        }
        if self.task.trim().is_empty() {
            return Err(w::no_task().into());
        }
        if self.when == (When::Every { minutes: 0 }) {
            return Err(w::a_minute().into());
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    routines: Vec<Routine>,
}

/// The user's routines file.
pub fn default_path() -> PathBuf {
    nova_paths::xdg::nova_config("routines.json")
}

/// The routines in `path`; none when there is no file. A bad file is an
/// error, not an empty list: nothing should be overwritten by mistake.
pub fn load(path: &Path) -> Result<Vec<Routine>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<File>(&text).map(|f| f.routines).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `routines` to `path`, whole or not at all.
pub fn save(path: &Path, routines: &[Routine]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&File { routines: routines.to_vec() }).map_err(|e| e.to_string())?;
    nova_paths::file::write_atomic(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bugs() -> Routine {
        Routine { name: "Искать баги".into(), enabled: true, when: When::Loop, profile: Some("Local agent".into()), provider: None, cwd: "~/projects/NovaOS".into(), task: "bugs".into() }
    }

    #[test]
    fn routines_round_trip_and_a_missing_file_is_none() {
        let dir = std::env::temp_dir().join(format!("nova-routines-{}", std::process::id()));
        let path = dir.join("routines.json");
        assert_eq!(load(&path), Ok(vec![]));
        let triage = Routine { name: "Разобрать находки".into(), when: When::Every { minutes: 1440 }, profile: None, task: "triage".into(), ..bugs() };
        save(&path, &[bugs(), triage.clone()]).unwrap();
        assert_eq!(load(&path).unwrap(), [bugs(), triage]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""when": "loop""#) && text.contains(r#""every": {"#), "{text}");
        assert!(!text.contains("enabled"), "defaults are not written: {text}");
        std::fs::write(&path, "{").unwrap();
        assert!(load(&path).is_err(), "a broken file is not an empty list");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_built_in_task_runs_its_text_and_bad_routines_say_why() {
        assert!(bugs().text().contains("охотник за багами"));
        assert!(bugs().text().contains(FINDINGS.trim_start_matches("~/")));
        assert_eq!(Routine { task: " проверь почту ".into(), ..bugs() }.text(), "проверь почту");
        assert_eq!(Routine { cwd: String::new(), ..bugs() }.dir(), nova_paths::xdg::home());
        assert_eq!(bugs().dir(), nova_paths::xdg::home().join("projects/NovaOS"));
        assert!(Routine { task: " ".into(), ..bugs() }.check().unwrap_err().contains("задания"));
        assert!(Routine { when: When::Every { minutes: 0 }, ..bugs() }.check().is_err());
    }
}
