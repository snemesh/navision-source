// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat on another computer, over SSH ([`nova_agent::remote`]: its
//! folder is `ssh://<host>/<path>`). The hosts to offer are the user's
//! `~/.ssh/config`, read on a thread of its own when the folder menu
//! first opens.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

/// How long the host's projects are waited for, past the connection's
/// own wait: `ls` of one folder answers at once; a host that hangs after
/// connecting is let go and its menu shows its recent folders only.
const LISTING: Duration = Duration::from_secs(20);
/// The most of a host's projects the menu offers.
const PROJECTS_SHOWN: usize = 30;

pub mod files;
pub(crate) mod link;

pub use nova_agent::remote::{folder, of, Remote, SCHEME};

/// The hosts of an `ssh_config`'s text: its `Host` lines' names, without
/// patterns (`*`, `?`, `!`), each once, as written.
pub fn hosts(config: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let Some((key, names)) = line.split_once(char::is_whitespace) else { continue };
        if !key.eq_ignore_ascii_case("host") {
            continue;
        }
        for name in names.split_whitespace() {
            if !name.contains(['*', '?', '!']) && !name.starts_with('-') && !out.iter().any(|o| o == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The projects of [`nova_agent::remote::PROJECTS`]'s answer: its lines
/// of `~/…` as the host gave them (the latest changed first), at most
/// [`PROJECTS_SHOWN`].
fn projects(answer: &str) -> Vec<String> {
    answer.lines().filter(|l| l.starts_with("~/")).take(PROJECTS_SHOWN).map(String::from).collect()
}

/// The hosts the folder menu offers: read once, off the window's thread,
/// when the menu first opens.
#[derive(Default)]
pub struct Hosts {
    list: Vec<String>,
    asked: bool,
    reading: Option<Receiver<Vec<String>>>,
    /// Each host's projects, once listed; asked again only while none came.
    projects: HashMap<String, Vec<String>>,
    listing: Vec<(String, Receiver<Vec<String>>)>,
}

impl Hosts {
    /// Read `~/.ssh/config` unless it was (`wake` when it is done).
    pub(crate) fn ask(&mut self, wake: &crate::Waker) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        let (tx, rx) = channel();
        let wake = wake.clone();
        let spawned = nova_jobs::spawn("nova-brain-hosts", wake, move || {
            let config = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".ssh/config"));
            let text = config.and_then(|c| std::fs::read_to_string(c).ok()).unwrap_or_default();
            let _ = tx.send(hosts(&text));
        });
        match spawned {
            Ok(_) => self.reading = Some(rx),
            Err(err) => tracing::warn!(%err, "cannot read the ssh hosts"),
        }
    }

    /// List `host`'s projects unless they were or are being (`wake`
    /// when they are).
    pub(crate) fn ask_projects(&mut self, host: &str, wake: &crate::Waker) {
        if self.projects.contains_key(host) || self.listing.iter().any(|(h, _)| h == host) {
            return;
        }
        let (tx, rx) = channel();
        let (name, wake) = (host.to_string(), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-host-ls", wake, move || {
            let remote = Remote { host: &name, path: "~" };
            let out = nova_agent::run::stdout_within(&mut remote.ask(nova_agent::remote::PROJECTS), LISTING).unwrap_or_default();
            let _ = tx.send(projects(&out));
        });
        match spawned {
            Ok(_) => self.listing.push((host.to_string(), rx)),
            Err(err) => tracing::warn!(%err, host, "cannot list the host's projects"),
        }
    }

    /// Take in the hosts and projects read. True when some came.
    pub(crate) fn take(&mut self) -> bool {
        let mut got = false;
        if let Some(list) = self.reading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.list, self.reading, got) = (list, None, true);
        }
        let mut still = Vec::new();
        for (host, rx) in std::mem::take(&mut self.listing) {
            match rx.try_recv() {
                // None (a host off, out of reach): asked again the next time.
                Ok(list) if list.is_empty() => {}
                Ok(list) => {
                    self.projects.insert(host, list);
                    got = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => still.push((host, rx)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        self.listing = still;
        got
    }

    /// `host`'s projects as listed (none before they are, or when it did
    /// not answer): `~/projects/name`.
    pub fn projects_of(&self, host: &str) -> &[String] {
        self.projects.get(host).map_or(&[], Vec::as_slice)
    }

    /// The hosts as read (none before they are).
    pub fn known(&self) -> &[String] {
        &self.list
    }

    /// The hosts as told otherwise (a test, the stand): not read again.
    pub fn set(&mut self, list: Vec<String>) {
        (self.list, self.asked) = (list, true);
    }

    /// `host`'s projects as told otherwise (a test, the stand).
    pub fn set_projects(&mut self, host: &str, list: Vec<String>) {
        self.projects.insert(host.to_string(), list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_are_the_configs_names() {
        let config = "Host *\n  ServerAliveInterval 30\nHost build-node bs\n  HostName 192.0.2.10\n\nhost mac !bad ?x\nMatch all\nHost build-node\n";
        assert_eq!(hosts(config), ["build-node", "bs", "mac"]);
    }

    #[test]
    fn a_hosts_projects_are_its_answers_lines() {
        assert_eq!(projects("~/projects/site\nmotd: hello\n~/projects/NovaOS\n"), ["~/projects/site", "~/projects/NovaOS"], "the host's order");
        assert_eq!(projects(""), Vec::<String>::new());
    }
}
