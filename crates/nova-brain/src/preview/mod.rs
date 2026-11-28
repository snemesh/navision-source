// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Превью»: the page the session's work can be looked at in — a local
//! server the agent started (its address in a command's output or in the
//! agent's words: `http://localhost:5173`), else an HTML file the session
//! changed — opened in NovaOS's browser beside the Помощник window
//! ([`place`]), the way Claude Code's preview shows a dev server next to
//! the chat. The browser stays a window of its own: the window has no web
//! engine to carry, and the page gets the browser's DevTools and the
//! agents' `web_page` eyes.
//!
//! A folder's own dev servers come from its `.claude/launch.json`
//! ([`launch`]): «Превью» starts them in «Терминал». The page opens in a
//! browser of its own profile with DevTools on, so an element of it can be
//! picked for the chat ([`pick`]).
//!
//! The transcript is read once per entry: [`Preview::servers`] goes on
//! from where it stopped, so a long session costs nothing per frame.

pub mod launch;
pub mod pick;
pub mod place;

use crate::changes::{Place, SessionChanges};
use crate::{ChangeKind, Entry, Event, Item};
use std::sync::mpsc::{channel, Receiver, Sender};

/// A page to preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What the button says: `localhost:5173`, `index.html`.
    pub label: String,
    pub url: String,
}

/// The local addresses seen in the shown session, and what opening said.
pub struct Preview {
    /// Whose transcript, and the seq read up to (the last entry is read
    /// again: streamed text grows in place).
    read: Option<(u64, u64)>,
    /// Addresses seen, the latest last.
    servers: Vec<String>,
    tx: Sender<String>,
    rx: Receiver<String>,
    /// The chat folder's `.claude/launch.json` ([`launch`]).
    pub launches: launch::Launches,
    /// An element of the page being picked for the chat ([`pick`]).
    pub pick: pick::Pick,
}

impl Default for Preview {
    fn default() -> Self {
        let (tx, rx) = channel();
        Preview { read: None, servers: Vec::new(), tx, rx, launches: Default::default(), pick: Default::default() }
    }
}

impl Preview {
    /// Take in what `transcript` (of `session`) added since the last call.
    pub fn servers(&mut self, session: u64, transcript: &[Entry]) -> &[String] {
        let from = match self.read {
            Some((s, seq)) if s == session && transcript.first().is_some_and(|e| e.seq <= seq) => seq,
            _ => {
                self.servers.clear();
                0
            }
        };
        let start = transcript.partition_point(|e| e.seq < from);
        for e in &transcript[start..] {
            let text = match &e.item {
                Item::Agent { event: Event::Text { delta, .. } | Event::ToolOutput { delta, .. } } => delta.as_str(),
                Item::Agent { event: Event::ToolFinished { output, .. } } => output.as_str(),
                _ => continue,
            };
            for url in local_urls(text) {
                self.servers.retain(|u| *u != url);
                self.servers.push(url);
            }
        }
        self.read = transcript.last().map(|e| (session, e.seq));
        &self.servers
    }

    /// Why the last preview did not open, if it did not.
    pub(crate) fn take(&mut self) -> Option<String> {
        self.rx.try_recv().ok()
    }
}

/// What can be previewed: the servers (latest first), then the changed
/// HTML files.
pub fn targets(servers: &[String], changes: Option<&SessionChanges>) -> Vec<Target> {
    let mut out: Vec<Target> = servers.iter().rev().map(|u| Target { label: u.trim_start_matches("http://").trim_start_matches("https://").trim_end_matches('/').to_string(), url: u.clone() }).collect();
    if let Some(c) = changes {
        let root = match &c.place {
            Place::Git { root, .. } => root,
            Place::Folder(dir) => dir,
        };
        // A host's file opens in no browser here.
        let here = root.to_str().and_then(crate::remote::of).is_none();
        for f in c.files.iter().filter(|f| here && f.kind != ChangeKind::Delete && is_html(&f.path)) {
            // `~/…` and absolute paths are the journal's names of files outside the folder.
            let path = root.join(nova_paths::xdg::expand_tilde(&f.path));
            let label = path.file_name().map_or_else(|| f.path.clone(), |n| n.to_string_lossy().into_owned());
            out.push(Target { label, url: nova_paths::uri::file_uri(&path) });
        }
    }
    out
}

fn is_html(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    low.ends_with(".html") || low.ends_with(".htm")
}

/// Hosts that mean this machine.
const LOCAL: [&str; 4] = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"];

/// The local web addresses in `text`: `http(s)://` and a host of this
/// machine, its port and path. `0.0.0.0` (what a server listens on) is
/// opened as `localhost`.
pub fn local_urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        // The scheme starts after the last char that is no letter (a `«` is two bytes).
        let scheme_start = rest[..i].char_indices().rfind(|(_, c)| !c.is_ascii_alphabetic()).map_or(0, |(j, c)| j + c.len_utf8());
        let scheme = &rest[scheme_start..i];
        let after = &rest[i + 3..];
        rest = after;
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            continue;
        }
        let end = after.find(|c: char| c.is_whitespace() || "\"'`<>)},;«»“”„".contains(c)).unwrap_or(after.len());
        // Markdown around it (`**…**`, `_…_`) and a sentence's end are not the address.
        // A `]` ends it too, as the text of a Markdown link `[http://…](http://…)` does: only the one
        // that closes the host `[::1]` is the address's own.
        let own = if after.starts_with('[') { after[..end].find(']').map_or(0, |j| j + 1) } else { 0 };
        let end = after[own..end].find(']').map_or(end, |j| own + j);
        let addr = after[..end].trim_end_matches(['.', ':', '*', '_', '!', '?']);
        let host_end = if addr.starts_with('[') { addr.find(']').map_or(addr.len(), |j| j + 1) } else { addr.find([':', '/', '?', '#']).unwrap_or(addr.len()) };
        let host = &addr[..host_end];
        if !LOCAL.iter().any(|l| l.eq_ignore_ascii_case(host)) {
            continue;
        }
        let tail = &addr[host_end..];
        // A port must be digits: `localhost:PORT` in a template is no address.
        if let Some(p) = tail.strip_prefix(':') {
            let digits = p.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.len());
            if digits == 0 || p[..digits].parse::<u16>().is_err() {
                continue;
            }
        }
        let host = if host == "0.0.0.0" { "localhost" } else { host };
        let url = format!("{}://{host}{tail}", scheme.to_ascii_lowercase());
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

impl crate::BrainApp {
    /// What «Превью» can open for the shown session.
    pub fn preview_targets(&mut self) -> Vec<Target> {
        let Some(id) = self.current else { return Vec::new() };
        let servers = self.preview.servers(id, &self.transcript).to_vec();
        targets(&servers, self.changes.shown())
    }

    /// Open `url` in the browser beside this window, on a thread of its own.
    pub fn open_preview(&mut self, url: &str) {
        // «Open a page first» is answered.
        if self.status.as_deref() == Some(crate::words::preview::no_page()) {
            self.status = None;
        }
        let (url, tx) = (url.to_string(), self.preview.tx.clone());
        let spawned = nova_jobs::spawn("nova-brain-preview", self.wake.clone(), move || {
            if let Err(why) = place::open(&url) {
                let _ = tx.send(why);
            }
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "preview: cannot start");
        }
    }

    /// Where a thread says why what it opened did not open ([`crate::beside`]).
    pub(crate) fn preview_tx(&self) -> Sender<String> {
        self.preview.tx.clone()
    }

    /// What opening a preview said, into the status line.
    pub(crate) fn take_preview(&mut self) -> bool {
        let read = self.preview.launches.take();
        match self.preview.take() {
            Some(why) => {
                self.status = Some(why);
                true
            }
            None => read,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileDiff;

    #[test]
    fn local_addresses_are_found_and_others_are_not() {
        let out = "  VITE v5.0.0  ready in 312 ms\n\n  ➜  Local:   http://localhost:5173/\n  ➜  Network: http://192.0.2.36:5173/\n";
        assert_eq!(local_urls(out), ["http://localhost:5173/"]);
        assert_eq!(local_urls("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ..."), ["http://localhost:8000/"]);
        assert_eq!(local_urls("open (http://127.0.0.1:3000/app?x=1)."), ["http://127.0.0.1:3000/app?x=1"]);
        assert_eq!(local_urls("`http://[::1]:8080`"), ["http://[::1]:8080"]);
        assert_eq!(local_urls("Сервер: **http://127.0.0.1:8765/**."), ["http://127.0.0.1:8765/"], "bold in Markdown");
        assert!(local_urls("see https://github.com/x and http://localhost:PORT and ftp://localhost:21").is_empty());
        assert!(local_urls("http://localhost.evil.com:80/").is_empty(), "only this machine");
    }

    #[test]
    fn servers_are_read_once_and_the_latest_comes_first() {
        let e = |seq, t: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::ToolFinished { id: "c".into(), ok: true, output: t.into() } } };
        let mut p = Preview::default();
        let mut t = vec![e(1, "http://localhost:3000"), e(2, "http://localhost:5173")];
        assert_eq!(p.servers(1, &t), ["http://localhost:3000", "http://localhost:5173"]);
        t.push(e(3, "again http://localhost:3000"));
        assert_eq!(p.servers(1, &t), ["http://localhost:5173", "http://localhost:3000"]);
        assert!(p.servers(2, &[]).is_empty(), "another session starts over");
        let changes = SessionChanges {
            place: Place::Folder("/p".into()),
            files: vec![FileDiff { path: "site/index.html".into(), kind: ChangeKind::Add, ..FileDiff::default() }, FileDiff { path: "old.html".into(), kind: ChangeKind::Delete, ..FileDiff::default() }, FileDiff { path: "a.rs".into(), ..FileDiff::default() }],
            hunks_of: None,
            from: crate::changes::Origin::Journal,
        };
        let all = targets(&["http://localhost:3000/".into(), "http://localhost:5173".into()], Some(&changes));
        let labels: Vec<&str> = all.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["localhost:5173", "localhost:3000", "index.html"]);
        assert_eq!(all[2].url, "file:///p/site/index.html");
        let outside = SessionChanges { files: vec![FileDiff { path: "/srv/www/a.html".into(), kind: ChangeKind::Add, ..FileDiff::default() }], ..changes };
        assert_eq!(targets(&[], Some(&outside))[0].url, "file:///srv/www/a.html", "a path outside the folder stays whole");
    }

    #[test]
    fn an_address_in_typographic_quotes_is_found_whole() {
        // A byte index inside `«` once panicked the window (#2269).
        assert_eq!(local_urls("Откройте «http://localhost:5173»"), ["http://localhost:5173"]);
        assert_eq!(local_urls("Сайт: “https://127.0.0.1:8080/app” готов"), ["https://127.0.0.1:8080/app"]);
        assert_eq!(local_urls("ёhttp://localhost:3000"), ["http://localhost:3000"]);
    }

    #[test]
    fn a_markdown_link_s_address_is_found_once() {
        // Its text ran on through `](` into the target: one more address, glued of both (#2487).
        assert_eq!(local_urls("Откройте [http://localhost:5173](http://localhost:5173)"), ["http://localhost:5173"]);
        assert_eq!(local_urls("[http://localhost:3000/a](http://localhost:3000/a) и [сайт](http://127.0.0.1:8080/)"), ["http://localhost:3000/a", "http://127.0.0.1:8080/"]);
        assert_eq!(local_urls("[http://[::1]:8080/x](http://[::1]:8080/x)"), ["http://[::1]:8080/x"], "the host's own bracket stays");
    }
}
