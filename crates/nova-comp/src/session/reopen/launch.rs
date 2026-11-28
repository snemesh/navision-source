// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program NovaOS started, as the layout snapshot keeps it to start it
//! again: how, on which desktop, and which process it was — and what a
//! new NovaOS does with it.

use serde::{Deserialize, Serialize};

/// One start of a program from the dock, the command bar or «Программы».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub pid: u32,
    /// When the process started ([`crate::fs::procfs::start_time`]): a pid that
    /// is another process's by now is not this one.
    pub start: u64,
    /// The app's name, as the power menu tells what opens again.
    pub name: String,
    pub how: How,
    /// The desktop (from 1) it opens its first window on, `NOVA_WORKSPACE`.
    pub workspace: usize,
}

/// How a program starts again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum How {
    /// The `exec` line of its installed app, as it was started.
    Exec { argv: Vec<String> },
    /// The dock's browser: started again with its tabs (Chrome's own
    /// session restore; measured to bring back every window and tab, docs/adr/0004).
    Browser,
}

/// Chrome's flag to open what it had open: the session it saved on its way
/// out (it exits cleanly when its compositor goes, `exit_type: SessionEnded`).
pub const RESTORE: &str = "--restore-last-session";

impl How {
    /// The command line, with `browser` the words of the dock's browser command.
    pub fn argv(&self, browser: &[String]) -> Vec<String> {
        match self {
            How::Exec { argv } => argv.clone(),
            How::Browser => browser.iter().cloned().chain([RESTORE.to_owned()]).collect(),
        }
    }
}

/// What a new NovaOS does with a launch the last one kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Its process is gone: start it again now.
    Start,
    /// Its process still lives: it may be one that reconnects (Qt 6), or
    /// one still on its way out. Started again when it ends, unless it
    /// connects first.
    Await,
}

/// `now`: when the process with that pid started, if there is one.
pub fn fate(launch: &Launch, now: Option<u64>) -> Fate {
    if now == Some(launch.start) {
        Fate::Await
    } else {
        Fate::Start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(how: How) -> Launch {
        Launch { pid: 42, start: 1000, name: "Gedit".into(), how, workspace: 2 }
    }

    #[test]
    fn the_browser_comes_back_with_its_tabs_and_an_app_as_it_was_started() {
        let browser = vec!["nova-browser".to_owned()];
        assert_eq!(launch(How::Browser).how.argv(&browser), ["nova-browser", RESTORE]);
        let exec = How::Exec { argv: vec!["gedit".into(), "--new-window".into()] };
        assert_eq!(exec.argv(&browser), ["gedit", "--new-window"]);
    }

    #[test]
    fn a_living_process_is_awaited_and_a_gone_or_other_one_started_again() {
        let l = launch(How::Browser);
        assert_eq!(fate(&l, Some(1000)), Fate::Await, "the same process, still there");
        assert_eq!(fate(&l, None), Fate::Start, "gone");
        assert_eq!(fate(&l, Some(2000)), Fate::Start, "the pid is another process's now");
    }

    #[test]
    fn launches_read_back_as_written() {
        for how in [How::Browser, How::Exec { argv: vec!["a b".into(), "c".into()] }] {
            let l = launch(how);
            let json = serde_json::to_string(&l).unwrap();
            assert_eq!(serde_json::from_str::<Launch>(&json).unwrap(), l, "{json}");
        }
    }
}
