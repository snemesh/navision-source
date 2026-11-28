// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a test browser showed a developer: console messages, failed and
//! finished network requests, and its tabs. Bounded rings — the oldest
//! entries make room for new ones and are counted — and the queries the
//! `web_*` tools answer. Pure: no socket, thread or clock.

use std::collections::VecDeque;

/// Entries each ring keeps.
pub const RING: usize = 500;

/// How serious a console message is, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

impl Level {
    /// A level as CDP names it (`console.*` types and `Log` levels).
    pub fn of_cdp(name: &str) -> Level {
        match name {
            "error" | "assert" => Level::Error,
            "warning" | "warn" => Level::Warning,
            "debug" | "verbose" => Level::Debug,
            _ => Level::Info,
        }
    }

    /// A level as the tools take it.
    pub fn parse(name: &str) -> Option<Level> {
        match name {
            "error" => Some(Level::Error),
            "warning" => Some(Level::Warning),
            "info" => Some(Level::Info),
            "debug" | "all" => Some(Level::Debug),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }
}

/// Where a console entry came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `console.log/warn/error…` of the page.
    Console,
    /// An exception nobody caught.
    Exception,
    /// The browser's own log (`network`, `security`, `javascript`…).
    Log(String),
}

impl Source {
    pub fn name(&self) -> &str {
        match self {
            Source::Console => "console",
            Source::Exception => "exception",
            Source::Log(s) => s,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleEntry {
    pub seq: u64,
    /// Milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub level: Level,
    pub source: Source,
    pub text: String,
    /// `url:line` of the code that logged it.
    pub place: Option<String>,
    /// The page (or frame) it happened in.
    pub page: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetEntry {
    pub seq: u64,
    pub at_ms: u64,
    pub method: Option<String>,
    pub url: String,
    /// The response's status, when there was one.
    pub status: Option<u16>,
    pub status_text: String,
    /// Why the request failed (`net::ERR_…`), when it did.
    pub failure: Option<String>,
    pub canceled: bool,
    /// `Document`, `Fetch`, `XHR`, `Script`…
    pub kind: Option<String>,
    pub page: String,
}

impl NetEntry {
    /// It failed, or the server answered with an error (4xx, 5xx).
    pub fn failed(&self) -> bool {
        self.failure.is_some() || self.status.is_some_and(|s| s >= 400)
    }

    /// `404 Not Found`, `net::ERR_CONNECTION_REFUSED`, `canceled`.
    pub fn result(&self) -> String {
        match (&self.failure, self.status) {
            (Some(_), _) if self.canceled => "canceled".into(),
            (Some(why), _) => why.clone(),
            (None, Some(s)) if self.status_text.is_empty() => s.to_string(),
            (None, Some(s)) => format!("{s} {}", self.status_text),
            (None, None) => "?".into(),
        }
    }
}

/// A bounded queue: past `cap`, the oldest goes and is counted.
#[derive(Debug, Clone)]
pub struct Ring<T> {
    items: VecDeque<T>,
    cap: usize,
    dropped: u64,
}

impl<T> Ring<T> {
    pub fn new(cap: usize) -> Self {
        Self { items: VecDeque::new(), cap: cap.max(1), dropped: 0 }
    }

    pub fn push(&mut self, item: T) {
        if self.items.len() == self.cap {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.items.push_back(item);
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// How many the ring let go.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// How far a tab's page has loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Unknown,
    Loading,
    /// DOMContentLoaded fired.
    Interactive,
    /// `load` fired.
    Complete,
}

impl Load {
    pub fn name(self) -> &'static str {
        match self {
            Load::Unknown => "unknown",
            Load::Loading => "loading",
            Load::Interactive => "interactive (DOM ready, still loading)",
            Load::Complete => "complete",
        }
    }
}

/// A tab of the browser.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub target: String,
    pub url: String,
    pub title: String,
    pub load: Load,
    /// Sequence number of its last news: the tab most recently busy is
    /// probably the one in front.
    pub touched: u64,
    pub closed: bool,
}

/// Everything one browser showed, from its start.
#[derive(Debug)]
pub struct Journal {
    pub console: Ring<ConsoleEntry>,
    /// Failed requests and error responses only: a busy page's traffic
    /// does not push them out.
    pub failures: Ring<NetEntry>,
    /// Every finished or failed request.
    pub traffic: Ring<NetEntry>,
    pub pages: Vec<Page>,
    /// When the browser was opened, ms since the epoch.
    pub opened_ms: u64,
    /// When the browser went (ms since the epoch) and why, once it did.
    pub ended: Option<(u64, String)>,
    seq: u64,
}

impl Journal {
    pub fn new(opened_ms: u64) -> Self {
        Self::with_ring(opened_ms, RING)
    }

    pub fn with_ring(opened_ms: u64, ring: usize) -> Self {
        Self { console: Ring::new(ring), failures: Ring::new(ring), traffic: Ring::new(ring), pages: Vec::new(), opened_ms, ended: None, seq: 0 }
    }

    /// The next sequence number, shared by every kind of entry.
    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn console(&mut self, mut e: ConsoleEntry) {
        e.seq = self.next_seq();
        self.console.push(e);
    }

    pub fn network(&mut self, mut e: NetEntry) {
        e.seq = self.next_seq();
        if e.failed() {
            self.failures.push(e.clone());
        }
        self.traffic.push(e);
    }

    /// The tab of `target`, made when new.
    pub fn page(&mut self, target: &str) -> &mut Page {
        let touched = self.next_seq();
        let i = match self.pages.iter().position(|p| p.target == target) {
            Some(i) => i,
            None => {
                self.pages.push(Page { target: target.into(), url: String::new(), title: String::new(), load: Load::Unknown, touched, closed: false });
                self.pages.len() - 1
            }
        };
        let page = &mut self.pages[i];
        page.touched = touched;
        page
    }

    pub fn url_of(&self, target: &str) -> String {
        self.pages.iter().find(|p| p.target == target).map(|p| p.url.clone()).unwrap_or_default()
    }

    /// The open tab with the latest news: the one probably in front (CDP
    /// does not say which tab has focus).
    pub fn active(&self) -> Option<&Page> {
        self.pages.iter().filter(|p| !p.closed).max_by_key(|p| p.touched)
    }

    /// Console entries after `since` at `min` or worse: the first `limit`
    /// of them with `since`, else the newest `limit`.
    pub fn console_since(&self, since: Option<u64>, min: Level, limit: usize) -> Vec<&ConsoleEntry> {
        pick(self.console.iter().filter(|e| e.level >= min), since, limit, |e| e.seq)
    }

    /// Requests after `since`; failures only, or every one.
    pub fn network_since(&self, since: Option<u64>, failed_only: bool, limit: usize) -> Vec<&NetEntry> {
        let ring = if failed_only { &self.failures } else { &self.traffic };
        pick(ring.iter(), since, limit, |e| e.seq)
    }

    /// The last sequence number given out.
    pub fn last_seq(&self) -> u64 {
        self.seq
    }
}

fn pick<'a, T>(items: impl DoubleEndedIterator<Item = &'a T>, since: Option<u64>, limit: usize, seq: impl Fn(&T) -> u64) -> Vec<&'a T> {
    match since {
        Some(s) => items.filter(|e| seq(e) > s).take(limit).collect(),
        None => {
            let mut newest: Vec<&T> = items.rev().take(limit).collect();
            newest.reverse();
            newest
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(level: Level, text: &str) -> ConsoleEntry {
        ConsoleEntry { seq: 0, at_ms: 1, level, source: Source::Console, text: text.into(), place: None, page: "http://x/".into() }
    }

    fn req(url: &str, status: Option<u16>, failure: Option<&str>) -> NetEntry {
        NetEntry { seq: 0, at_ms: 1, method: Some("GET".into()), url: url.into(), status, status_text: String::new(), failure: failure.map(Into::into), canceled: false, kind: None, page: String::new() }
    }

    #[test]
    fn rings_keep_the_newest_and_count_the_rest() {
        let mut r = Ring::new(3);
        for i in 0..5 {
            r.push(i);
        }
        assert_eq!(r.iter().copied().collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!((r.len(), r.dropped()), (3, 2));
    }

    #[test]
    fn levels_from_cdp_and_from_the_tools() {
        assert_eq!(Level::of_cdp("assert"), Level::Error);
        assert_eq!(Level::of_cdp("warning"), Level::Warning);
        assert_eq!(Level::of_cdp("verbose"), Level::Debug);
        assert_eq!(Level::of_cdp("log"), Level::Info);
        assert_eq!(Level::of_cdp("table"), Level::Info);
        assert_eq!(Level::parse("all"), Some(Level::Debug));
        assert_eq!(Level::parse("loud"), None);
        assert!(Level::Error > Level::Warning && Level::Warning > Level::Info);
    }

    #[test]
    fn console_queries_filter_by_level_and_page_by_seq() {
        let mut j = Journal::with_ring(0, 10);
        j.console(msg(Level::Info, "a"));
        j.console(msg(Level::Error, "b"));
        j.console(msg(Level::Warning, "c"));
        j.console(msg(Level::Error, "d"));
        let texts = |v: Vec<&ConsoleEntry>| v.iter().map(|e| e.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(j.console_since(None, Level::Debug, 50)), ["a", "b", "c", "d"]);
        assert_eq!(texts(j.console_since(None, Level::Warning, 50)), ["b", "c", "d"]);
        assert_eq!(texts(j.console_since(None, Level::Debug, 2)), ["c", "d"], "the newest without since");
        assert_eq!(texts(j.console_since(Some(1), Level::Debug, 2)), ["b", "c"], "the next ones with since");
        assert_eq!(texts(j.console_since(Some(4), Level::Debug, 2)), Vec::<String>::new());
    }

    #[test]
    fn failures_have_their_own_ring() {
        let mut j = Journal::with_ring(0, 2);
        j.network(req("http://x/missing", Some(404), None));
        for i in 0..5 {
            j.network(req(&format!("http://x/{i}"), Some(200), None));
        }
        assert_eq!(j.network_since(None, true, 10).len(), 1, "busy traffic does not push failures out");
        assert_eq!(j.network_since(None, false, 10).len(), 2);
        assert_eq!(j.traffic.dropped(), 4);
    }

    #[test]
    fn results_read_like_devtools() {
        let mut r = req("u", Some(404), None);
        r.status_text = "Not Found".into();
        assert_eq!(r.result(), "404 Not Found");
        assert!(r.failed());
        assert!(!req("u", Some(304), None).failed());
        assert_eq!(req("u", None, Some("net::ERR_CONNECTION_REFUSED")).result(), "net::ERR_CONNECTION_REFUSED");
        let mut c = req("u", None, Some("net::ERR_ABORTED"));
        c.canceled = true;
        assert_eq!(c.result(), "canceled");
    }

    #[test]
    fn the_active_tab_is_the_one_with_the_latest_news() {
        let mut j = Journal::new(0);
        j.page("A").url = "http://a/".into();
        j.page("B").url = "http://b/".into();
        assert_eq!(j.active().unwrap().target, "B");
        j.page("A").load = Load::Complete;
        assert_eq!(j.active().unwrap().target, "A");
        j.page("A").closed = true;
        assert_eq!(j.active().unwrap().target, "B");
        assert_eq!(j.url_of("A"), "http://a/");
        assert_eq!(j.url_of("Z"), "");
    }
}
