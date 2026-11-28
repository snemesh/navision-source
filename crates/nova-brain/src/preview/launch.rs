// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A folder's dev servers, as Claude Code's `.claude/launch.json`: each
//! configuration names a server, what runs it and the port it answers on
//! (`{"configurations": [{"name": "web", "runtimeExecutable": "npm",
//! "runtimeArgs": ["run", "dev"], "port": 5173}]}`). «Превью» starts one in
//! a tab of «Терминал» of the chat's folder — its output in view, its end
//! with the tab — and opens its port beside the window.
//!
//! The file is read on a thread of its own when the pane is drawn for a
//! folder it has not read, and again after each of the agent's turns (an
//! agent asked to write it just did). Nothing is read while the pane is closed.

use crate::BrainApp;
use std::{
    ffi::OsString,
    path::Path,
    sync::mpsc::{channel, Receiver},
};

/// Where the file is in a folder.
pub const FILE: &str = ".claude/launch.json";
/// The most bytes of it read: a file of a few configurations is a few
/// hundred; one this long is no launch file.
const MOST_BYTES: u64 = 64 * 1024;

/// A dev server of the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub argv: Vec<String>,
    pub port: Option<u16>,
}

impl Server {
    /// Its command line as «Терминал» names its tab.
    pub fn command(&self) -> String {
        self.argv.join(" ")
    }
    /// The page it serves.
    pub fn url(&self) -> Option<String> {
        self.port.map(|p| format!("http://localhost:{p}"))
    }
}

/// The servers of a launch file's `json`; a configuration with nothing to run is left out.
pub fn parse(json: &str) -> Result<Vec<Server>, String> {
    let file: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let configs = file.get("configurations").and_then(|c| c.as_array()).map_or(&[][..], |c| c.as_slice());
    let text = |c: &serde_json::Value, key: &str| c.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok(configs
        .iter()
        .filter_map(|c| {
            let program = text(c, "runtimeExecutable");
            if program.trim().is_empty() {
                return None;
            }
            let args = c.get("runtimeArgs").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|a| a.as_str().map(String::from));
            let name = Some(text(c, "name")).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| program.clone());
            let port = c.get("port").and_then(|p| p.as_u64()).and_then(|p| u16::try_from(p).ok());
            Some(Server { name, argv: std::iter::once(program).chain(args).collect(), port })
        })
        .collect())
}

/// What the folder's file says: `None` when it has none.
type Read = Option<Result<Vec<Server>, String>>;

/// The launch file of the shown folder.
#[derive(Default)]
pub struct Launches {
    /// The folder read, and what its file said.
    read: Option<(String, Read)>,
    /// The folder being read now.
    reading: Option<(String, Receiver<Read>)>,
    /// Read it again on the next look: a turn ended.
    stale: bool,
}

impl Launches {
    /// What the file of `folder` says, if it was read.
    pub fn of(&self, folder: &str) -> Option<&Read> {
        self.read.as_ref().filter(|(f, _)| f == folder).map(|(_, r)| r)
    }

    /// A turn ended: read the file again when it is looked at.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Whether `folder`'s file is to be read now.
    fn due(&self, folder: &str) -> bool {
        let reading = self.reading.as_ref().is_some_and(|(f, _)| f == folder);
        !reading && (self.stale || self.of(folder).is_none())
    }

    /// Take a reading that came; true when one did.
    pub(crate) fn take(&mut self) -> bool {
        let Some((folder, rx)) = &self.reading else { return false };
        let Ok(read) = rx.try_recv() else { return false };
        self.read = Some((folder.clone(), read));
        self.reading = None;
        true
    }
}

/// The launch file in `folder`, read.
fn read(folder: &Path) -> Read {
    use std::io::Read as _;
    let file = match std::fs::File::open(folder.join(FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(e.to_string())),
    };
    let mut text = String::new();
    if let Err(e) = file.take(MOST_BYTES).read_to_string(&mut text) {
        return Some(Err(e.to_string()));
    }
    Some(parse(&text))
}

impl BrainApp {
    /// «Превью» is drawn: the servers of the chat's folder, read unless they are.
    pub fn want_launches(&mut self) {
        let folder = self.session_folder();
        let launches = &mut self.preview.launches;
        if !launches.due(&folder) {
            return;
        }
        launches.stale = false;
        let (tx, rx) = channel();
        let (path, wake) = (folder.clone(), self.wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-launch", wake, move || {
            let _ = tx.send(read(Path::new(&path)));
        });
        match spawned {
            Ok(_) => launches.reading = Some((folder, rx)),
            Err(err) => tracing::warn!(%err, "cannot read the launch file"),
        }
    }

    /// The servers of the chat's folder: `None` while not read, `Some(None)`
    /// with no launch file.
    pub fn launches(&self) -> Option<&Read> {
        self.preview.launches.of(&self.session_folder())
    }

    /// Whether `server` runs in a tab of «Терминал» now: its tab and where.
    pub fn server_tab(&self, server: &Server) -> Option<usize> {
        let command = server.command();
        self.terminals.tabs.iter().position(|t| t.command == command && t.ended().is_none())
    }

    /// ▶: `server` starts in a new tab of «Терминал», which opens to show it.
    pub fn start_server(&mut self, server: &Server) {
        if self.server_tab(server).is_some() {
            return;
        }
        self.want_terminals();
        if !self.layout.is_open(crate::terminal::TERMINAL) {
            self.layout.toggle(crate::terminal::TERMINAL);
        }
        self.open_terminal(server.argv.iter().map(OsString::from).collect());
    }

    /// ■: its tab closes, and the server with it.
    pub fn stop_server(&mut self, server: &Server) {
        if let Some(i) = self.server_tab(server) {
            self.terminals.close(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_file_names_its_servers() {
        let json = r#"{"version": "0.0.1", "configurations": [
            {"name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev"], "port": 5173},
            {"name": "api", "runtimeExecutable": "cargo", "runtimeArgs": ["run"], "env": {"X": "1"}},
            {"name": "nothing"}
        ]}"#;
        let servers = parse(json).unwrap();
        assert_eq!(servers.len(), 2, "one with nothing to run is left out");
        assert_eq!((servers[0].command(), servers[0].url().as_deref()), ("npm run dev".into(), Some("http://localhost:5173")));
        assert_eq!((servers[1].name.as_str(), servers[1].url()), ("api", None));
        assert!(parse("{ not json").is_err());
        assert_eq!(parse("{}").unwrap(), Vec::new());
    }

    #[test]
    fn the_file_is_read_once_a_folder_and_again_after_a_turn() {
        let dir = std::env::temp_dir().join(format!("nova-brain-launch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        assert_eq!(read(&dir), None, "no file");
        std::fs::write(dir.join(FILE), r#"{"configurations":[{"name":"web","runtimeExecutable":"npm","runtimeArgs":["start"]}]}"#).unwrap();
        assert_eq!(read(&dir).unwrap().unwrap()[0].command(), "npm start");
        let mut l = Launches::default();
        assert!(l.due("/a"));
        l.read = Some(("/a".into(), None));
        assert!(!l.due("/a") && l.due("/b"), "read: not again, another folder is");
        l.stale();
        assert!(l.due("/a"), "after a turn");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
