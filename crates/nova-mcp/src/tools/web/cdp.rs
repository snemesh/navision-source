// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Chrome DevTools Protocol as the eyes need it, without the socket:
//! frames from the browser in, journal entries and the commands to send
//! back out. Only reading domains are ever enabled — no navigation, input
//! or script evaluation goes out from here.
//!
//! The browser connection discovers targets; every tab (`page`) is attached
//! with a flat session, and inside it frames of other sites and workers are
//! attached the same way. Each session gets `Runtime`, `Log` and `Network`
//! (tabs also `Page` and its lifecycle events, for their load state).
//! `Runtime.enable`, `Log.enable` and `Page.setLifecycleEventsEnabled`
//! replay what happened before, so a page that broke (or finished loading)
//! while the browser was starting is still seen; requests that ended before
//! then are not — the browser's replayed «Failed to load resource» tells
//! of their errors.

use super::journal::{ConsoleEntry, Journal, Level, Load, NetEntry, Source};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// Requests in flight whose method and URL are remembered for their answer.
const IN_FLIGHT: usize = 1000;
/// Console text past this many characters is cut.
const MAX_TEXT: usize = 2000;
/// URLs past this many characters are cut: a page can make them as long as
/// it likes, and every one is kept in the journal.
const MAX_URL: usize = 2000;
/// The head (`data:image/png;base64`) of a `data:` URL kept at most.
const MAX_DATA_HEAD: usize = 100;
/// A CDP timestamp further than this from our own clock is not trusted.
const CLOCK_SLACK_MS: u64 = 24 * 3600 * 1000;

/// An attached session: whose it is.
#[derive(Debug, Clone)]
struct Attached {
    target: String,
    kind: String,
}

/// Follows one browser connection.
#[derive(Debug, Default)]
pub struct Tracker {
    next_id: u64,
    sessions: HashMap<String, Attached>,
    /// Targets an attach was asked for (or done).
    attaching: Vec<String>,
    requests: HashMap<String, (String, String)>,
    order: VecDeque<String>,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn command(&mut self, method: &str, params: Value, session: Option<&str>) -> String {
        self.next_id += 1;
        let mut c = json!({ "id": self.next_id, "method": method, "params": params });
        if let Some(s) = session {
            c["sessionId"] = json!(s);
        }
        c.to_string()
    }

    /// What to send first on a browser connection.
    pub fn start(&mut self) -> Vec<String> {
        vec![self.command("Target.setDiscoverTargets", json!({ "discover": true }), None)]
    }

    /// Take a frame the browser sent, at `now_ms` (since the epoch): the
    /// journal learns what it says; the result is what to send back.
    pub fn feed(&mut self, frame: &str, journal: &mut Journal, now_ms: u64) -> Vec<String> {
        let Ok(msg) = serde_json::from_str::<Value>(frame) else { return Vec::new() };
        // Answers to our commands carry nothing the journal needs.
        let Some(method) = msg["method"].as_str() else { return Vec::new() };
        let p = &msg["params"];
        let session = msg["sessionId"].as_str();
        let owner = session.and_then(|s| self.sessions.get(s)).cloned();
        let page_url = owner.as_ref().map(|o| journal.url_of(&o.target)).unwrap_or_default();
        let mut out = Vec::new();
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let info = &p["targetInfo"];
                if info["type"] == "page" {
                    let target = str_of(&info["targetId"]);
                    let page = journal.page(&target);
                    page.url = url_of(&info["url"]);
                    page.title = str_of(&info["title"]);
                    if !self.attaching.contains(&target) {
                        self.attaching.push(target.clone());
                        out.push(self.command("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), None));
                    }
                }
            }
            "Target.targetDestroyed" => {
                let target = str_of(&p["targetId"]);
                if let Some(page) = journal.pages.iter_mut().find(|pg| pg.target == target) {
                    page.closed = true;
                }
                self.attaching.retain(|t| *t != target);
            }
            "Target.attachedToTarget" => {
                let (id, info) = (str_of(&p["sessionId"]), &p["targetInfo"]);
                let kind = str_of(&info["type"]);
                let target = str_of(&info["targetId"]);
                self.sessions.insert(id.clone(), Attached { target, kind: kind.clone() });
                let s = Some(id.as_str());
                out.push(self.command("Runtime.enable", json!({}), s));
                if matches!(kind.as_str(), "page" | "iframe") {
                    out.push(self.command("Log.enable", json!({}), s));
                    out.push(self.command("Page.enable", json!({}), s));
                }
                if kind == "page" {
                    // Replays how far the page got already (commit,
                    // DOMContentLoaded, load), then follows it.
                    out.push(self.command("Page.setLifecycleEventsEnabled", json!({ "enabled": true }), s));
                }
                out.push(self.command("Network.enable", json!({}), s));
                if matches!(kind.as_str(), "page" | "iframe") {
                    out.push(self.command("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }), s));
                }
                if p["waitingForDebugger"] == true {
                    out.push(self.command("Runtime.runIfWaitingForDebugger", json!({}), s));
                }
            }
            "Target.detachedFromTarget" => {
                if let Some(a) = p["sessionId"].as_str().and_then(|s| self.sessions.remove(s)) {
                    self.attaching.retain(|t| *t != a.target);
                }
            }
            "Runtime.consoleAPICalled" => {
                let kind = p["type"].as_str().unwrap_or("log");
                let text = p["args"].as_array().map(|a| a.iter().map(remote).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                if !text.is_empty() || matches!(kind, "error" | "assert" | "warning") {
                    let place = p["stackTrace"]["callFrames"].get(0).and_then(frame_place);
                    journal.console(ConsoleEntry { seq: 0, at_ms: when(&p["timestamp"], now_ms), level: Level::of_cdp(kind), source: Source::Console, text: cut(&text), place, page: page_url });
                }
            }
            "Runtime.exceptionThrown" => {
                let d = &p["exceptionDetails"];
                let head = d["text"].as_str().unwrap_or("Uncaught");
                let text = match d["exception"]["description"].as_str().or(d["exception"]["value"].as_str()) {
                    Some(desc) => format!("{head} {desc}"),
                    None => head.to_string(),
                };
                let place = d["url"].as_str().filter(|u| !u.is_empty()).map(|u| format!("{}:{}", short_url(u), d["lineNumber"].as_u64().unwrap_or(0) + 1)).or_else(|| d["stackTrace"]["callFrames"].get(0).and_then(frame_place));
                journal.console(ConsoleEntry { seq: 0, at_ms: when(&p["timestamp"], now_ms), level: Level::Error, source: Source::Exception, text: cut(&text), place, page: page_url });
            }
            "Log.entryAdded" => {
                let e = &p["entry"];
                let place = e["url"].as_str().filter(|u| !u.is_empty()).map(|u| match e["lineNumber"].as_u64() {
                    Some(n) => format!("{}:{}", short_url(u), n + 1),
                    None => short_url(u),
                });
                let source = Source::Log(e["source"].as_str().unwrap_or("other").to_string());
                journal.console(ConsoleEntry { seq: 0, at_ms: when(&e["timestamp"], now_ms), level: Level::of_cdp(e["level"].as_str().unwrap_or("info")), source, text: cut(&str_of(&e["text"])), place, page: page_url });
            }
            "Network.requestWillBeSent" => {
                let r = &p["request"];
                self.remember(str_of(&p["requestId"]), str_of(&r["method"]), url_of(&r["url"]));
            }
            "Network.responseReceived" => {
                let r = &p["response"];
                let url = url_of(&r["url"]);
                if !url.starts_with("data:") {
                    let method = self.requests.get(p["requestId"].as_str().unwrap_or("")).map(|(m, _)| m.clone());
                    let status = r["status"].as_f64().map(|s| s as u16);
                    journal.network(NetEntry { seq: 0, at_ms: now_ms, method, url, status, status_text: str_of(&r["statusText"]), failure: None, canceled: false, kind: p["type"].as_str().map(Into::into), page: page_url });
                }
            }
            "Network.loadingFailed" => {
                let id = str_of(&p["requestId"]);
                let (method, url) = self.forget(&id).map_or((None, String::new()), |(m, u)| (Some(m), u));
                let mut why = str_of(&p["errorText"]);
                if let Some(blocked) = p["blockedReason"].as_str() {
                    why = format!("{why} (blocked: {blocked})");
                }
                journal.network(NetEntry { seq: 0, at_ms: now_ms, method, url, status: None, status_text: String::new(), failure: Some(why), canceled: p["canceled"] == true, kind: p["type"].as_str().map(Into::into), page: page_url });
            }
            "Network.loadingFinished" => {
                self.forget(p["requestId"].as_str().unwrap_or(""));
            }
            _ => {
                // Load state of a tab's main frame.
                let Some(owner) = owner.filter(|o| o.kind == "page") else { return out };
                let main = p["frameId"].as_str() == Some(owner.target.as_str());
                match method {
                    "Page.lifecycleEvent" if main => match p["name"].as_str() {
                        Some("init") => journal.page(&owner.target).load = Load::Loading,
                        Some("DOMContentLoaded") => journal.page(&owner.target).load = Load::Interactive,
                        Some("load") => journal.page(&owner.target).load = Load::Complete,
                        _ => {}
                    },
                    "Page.frameStartedLoading" if main => journal.page(&owner.target).load = Load::Loading,
                    "Page.domContentEventFired" => journal.page(&owner.target).load = Load::Interactive,
                    "Page.loadEventFired" => journal.page(&owner.target).load = Load::Complete,
                    "Page.frameNavigated" if p["frame"]["parentId"].is_null() => {
                        let url = url_of(&p["frame"]["url"]);
                        journal.page(&owner.target).url = url;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn remember(&mut self, id: String, method: String, url: String) {
        if self.requests.insert(id.clone(), (method, url)).is_none() {
            self.order.push_back(id);
            while self.order.len() > IN_FLIGHT {
                if let Some(old) = self.order.pop_front() {
                    self.requests.remove(&old);
                }
            }
        }
    }

    fn forget(&mut self, id: &str) -> Option<(String, String)> {
        let r = self.requests.remove(id);
        if r.is_some() {
            self.order.retain(|o| o != id);
        }
        r
    }
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// A CDP `Runtime.Timestamp` (ms since the epoch), unless it is far from
/// our clock; then `now`.
fn when(ts: &Value, now: u64) -> u64 {
    ts.as_f64().map(|t| t as u64).filter(|&t| t.abs_diff(now) <= CLOCK_SLACK_MS).unwrap_or(now)
}

/// `url:line` of a stack frame (CDP lines count from 0).
fn frame_place(f: &Value) -> Option<String> {
    let url = f["url"].as_str().filter(|u| !u.is_empty())?;
    Some(format!("{}:{}", short_url(url), f["lineNumber"].as_u64().unwrap_or(0) + 1))
}

/// A console argument as DevTools prints it, roughly.
fn remote(o: &Value) -> String {
    match &o["value"] {
        Value::String(s) => s.clone(),
        Value::Null if o.get("value").is_none() => o["unserializableValue"].as_str().or(o["description"].as_str()).unwrap_or(o["type"].as_str().unwrap_or("?")).to_string(),
        v => v.to_string(),
    }
}

/// A URL from the browser, as the journal keeps it ([`short_url`]).
fn url_of(v: &Value) -> String {
    short_url(v.as_str().unwrap_or(""))
}

/// A URL of a sane length: a `data:` URL is its scheme and type with its
/// length (`data:image/png;base64,… (123456 characters)`), any other is cut
/// past [`MAX_URL`] characters.
fn short_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("data:") {
        let head = rest.split(',').next().unwrap_or("");
        let head = match head.char_indices().nth(MAX_DATA_HEAD) {
            Some((i, _)) => format!("{}…", &head[..i]),
            None => head.to_string(),
        };
        return format!("data:{head},… ({} characters)", url.chars().count());
    }
    match url.char_indices().nth(MAX_URL) {
        Some((i, _)) => format!("{}…", &url[..i]),
        None => url.to_string(),
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn urls_are_kept_short() {
        assert_eq!(super::short_url("http://localhost:8000/a?b=1"), "http://localhost:8000/a?b=1");
        let long = format!("http://x/{}", "й".repeat(5000));
        let short = super::short_url(&long);
        assert_eq!(short.chars().count(), super::MAX_URL + 1);
        assert!(short.ends_with('…') && short.starts_with("http://x/"));
        let data = format!("data:image/png;base64,{}", "A".repeat(100_000));
        assert_eq!(super::short_url(&data), "data:image/png;base64,… (100022 characters)");
        let odd = format!("data:{}", "x".repeat(500));
        assert!(super::short_url(&odd).chars().count() < 150, "a head without a comma is cut too");
    }

    use super::*;

    const NOW: u64 = 1_793_000_000_000;

    /// Frames as Chrome 156 sends them (trimmed of fields nobody reads).
    const OPENING: &[&str] = &[
        r#"{"id":1,"result":{}}"#,
        r#"{"method":"Target.targetCreated","params":{"targetInfo":{"targetId":"T1","type":"page","title":"localhost:8000/","url":"http://localhost:8000/","attached":false,"canAccessOpener":false,"browserContextId":"C1"}}}"#,
        r#"{"method":"Target.targetCreated","params":{"targetInfo":{"targetId":"B1","type":"browser","title":"","url":"","attached":true}}}"#,
        r#"{"method":"Target.attachedToTarget","params":{"sessionId":"S1","targetInfo":{"targetId":"T1","type":"page","title":"Тест","url":"http://localhost:8000/","attached":true},"waitingForDebugger":false}}"#,
        r#"{"id":2,"result":{"sessionId":"S1"}}"#,
    ];

    const PAGE: &[&str] = &[
        r#"{"method":"Target.targetInfoChanged","params":{"targetInfo":{"targetId":"T1","type":"page","title":"Тест","url":"http://localhost:8000/","attached":true}}}"#,
        r#"{"method":"Runtime.consoleAPICalled","params":{"type":"error","args":[{"type":"string","value":"boom"},{"type":"number","value":42,"description":"42"},{"type":"object","className":"Object","description":"Object","objectId":"1"}],"executionContextId":1,"timestamp":1793000000123.5,"stackTrace":{"callFrames":[{"functionName":"","scriptId":"5","url":"http://localhost:8000/","lineNumber":7,"columnNumber":14}]}},"sessionId":"S1"}"#,
        r#"{"method":"Runtime.exceptionThrown","params":{"timestamp":1793000000200,"exceptionDetails":{"exceptionId":1,"text":"Uncaught","lineNumber":9,"columnNumber":5,"scriptId":"5","url":"http://localhost:8000/app.js","exception":{"type":"object","subtype":"error","className":"TypeError","description":"TypeError: x is not a function\n    at http://localhost:8000/app.js:10:5"}}},"sessionId":"S1"}"#,
        r#"{"method":"Network.requestWillBeSent","params":{"requestId":"R7","loaderId":"L1","documentURL":"http://localhost:8000/","request":{"url":"http://localhost:8000/missing.json","method":"GET","headers":{}},"timestamp":5.1,"wallTime":1793000000.3,"type":"Fetch"},"sessionId":"S1"}"#,
        r#"{"method":"Network.responseReceived","params":{"requestId":"R7","loaderId":"L1","timestamp":5.2,"type":"Fetch","response":{"url":"http://localhost:8000/missing.json","status":404,"statusText":"File not found","headers":{},"mimeType":"text/html"}},"sessionId":"S1"}"#,
        r#"{"method":"Network.loadingFinished","params":{"requestId":"R7","timestamp":5.3,"encodedDataLength":469},"sessionId":"S1"}"#,
        r#"{"method":"Log.entryAdded","params":{"entry":{"source":"network","level":"error","text":"Failed to load resource: the server responded with a status of 404 (File not found)","timestamp":1793000000250.1,"url":"http://localhost:8000/missing.json","networkRequestId":"R7"}},"sessionId":"S1"}"#,
        r#"{"method":"Network.requestWillBeSent","params":{"requestId":"R8","request":{"url":"http://localhost:1/api","method":"POST"},"type":"XHR"},"sessionId":"S1"}"#,
        r#"{"method":"Network.loadingFailed","params":{"requestId":"R8","timestamp":6.0,"type":"XHR","errorText":"net::ERR_CONNECTION_REFUSED","canceled":false},"sessionId":"S1"}"#,
        r#"{"method":"Page.frameStartedLoading","params":{"frameId":"T1"},"sessionId":"S1"}"#,
        r#"{"method":"Page.frameNavigated","params":{"frame":{"id":"T1","loaderId":"L2","url":"http://localhost:8000/next","securityOrigin":"http://localhost:8000","mimeType":"text/html"},"type":"Navigation"},"sessionId":"S1"}"#,
        r#"{"method":"Page.domContentEventFired","params":{"timestamp":7.0},"sessionId":"S1"}"#,
        r#"{"method":"Page.loadEventFired","params":{"timestamp":7.5},"sessionId":"S1"}"#,
    ];

    fn methods(cmds: &[String]) -> Vec<(String, Option<String>)> {
        cmds.iter()
            .map(|c| {
                let v: Value = serde_json::from_str(c).unwrap();
                (v["method"].as_str().unwrap().to_string(), v["sessionId"].as_str().map(Into::into))
            })
            .collect()
    }

    fn opened() -> (Tracker, Journal, Vec<String>) {
        let (mut t, mut j) = (Tracker::new(), Journal::new(NOW));
        let mut sent = t.start();
        for f in OPENING {
            sent.extend(t.feed(f, &mut j, NOW));
        }
        (t, j, sent)
    }

    #[test]
    fn tabs_are_discovered_attached_and_watched_with_reading_domains_only() {
        let (_, j, sent) = opened();
        let m = methods(&sent);
        let s1 = Some("S1".to_string());
        assert_eq!(
            m,
            [
                ("Target.setDiscoverTargets".into(), None),
                ("Target.attachToTarget".into(), None),
                ("Runtime.enable".into(), s1.clone()),
                ("Log.enable".into(), s1.clone()),
                ("Page.enable".into(), s1.clone()),
                ("Page.setLifecycleEventsEnabled".into(), s1.clone()),
                ("Network.enable".into(), s1.clone()),
                ("Target.setAutoAttach".into(), s1),
            ]
        );
        let ids: Vec<u64> = sent.iter().map(|c| serde_json::from_str::<Value>(c).unwrap()["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8],"every command has its own id");
        assert_eq!(j.pages.len(), 1, "the browser target is not a tab");
        assert_eq!(j.active().unwrap().url, "http://localhost:8000/");
        for (method, _) in &m {
            assert!(!["Page.navigate", "Runtime.evaluate", "Input.dispatchMouseEvent", "Page.reload"].contains(&method.as_str()));
        }
    }

    #[test]
    fn a_tab_is_attached_once() {
        let (mut t, mut j, _) = opened();
        let again = r#"{"method":"Target.targetInfoChanged","params":{"targetInfo":{"targetId":"T1","type":"page","title":"Тест","url":"http://localhost:8000/","attached":true}}}"#;
        assert!(t.feed(again, &mut j, NOW).is_empty());
        assert_eq!(j.pages[0].title, "Тест");
    }

    #[test]
    fn console_exceptions_log_and_network_land_in_the_journal() {
        let (mut t, mut j, _) = opened();
        for f in PAGE {
            assert!(t.feed(f, &mut j, NOW + 1000).is_empty(), "{f}");
        }
        let c: Vec<_> = j.console.iter().collect();
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].level, &c[0].source, c[0].text.as_str()), (Level::Error, &Source::Console, "boom 42 Object"));
        assert_eq!(c[0].place.as_deref(), Some("http://localhost:8000/:8"));
        assert_eq!(c[0].at_ms, 1_793_000_000_123, "the browser's own time");
        assert_eq!(c[0].page, "http://localhost:8000/");
        assert_eq!(c[1].source, Source::Exception);
        assert!(c[1].text.starts_with("Uncaught TypeError: x is not a function"), "{}", c[1].text);
        assert_eq!(c[1].place.as_deref(), Some("http://localhost:8000/app.js:10"));
        assert_eq!(c[2].source, Source::Log("network".into()));
        assert!(c[2].text.contains("404"));
        let f: Vec<_> = j.failures.iter().collect();
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].method.as_deref(), f[0].url.as_str(), f[0].status, f[0].kind.as_deref()), (Some("GET"), "http://localhost:8000/missing.json", Some(404), Some("Fetch")));
        assert_eq!(f[0].result(), "404 File not found");
        assert_eq!((f[1].method.as_deref(), f[1].url.as_str()), (Some("POST"), "http://localhost:1/api"));
        assert_eq!(f[1].result(), "net::ERR_CONNECTION_REFUSED");
        assert_eq!(f[1].at_ms, NOW + 1000, "network times are ours");
        assert!(t.requests.is_empty() && t.order.is_empty(), "finished requests are forgotten");
        let page = j.active().unwrap();
        assert_eq!((page.url.as_str(), page.load), ("http://localhost:8000/next", Load::Complete));
        let seqs: Vec<u64> = j.console.iter().map(|e| e.seq).chain(j.failures.iter().map(|e| e.seq)).collect();
        assert!(seqs.iter().all(|&s| s > 0));
    }

    #[test]
    fn a_tab_that_loaded_before_we_came_reports_it_on_attach() {
        let (mut t, mut j, _) = opened();
        // Replayed by Page.setLifecycleEventsEnabled; a frame's own events do not count.
        for f in [
            r#"{"method":"Page.lifecycleEvent","params":{"frameId":"T1","loaderId":"L1","name":"commit","timestamp":3.1},"sessionId":"S1"}"#,
            r#"{"method":"Page.lifecycleEvent","params":{"frameId":"T1","loaderId":"L1","name":"DOMContentLoaded","timestamp":3.2},"sessionId":"S1"}"#,
            r#"{"method":"Page.lifecycleEvent","params":{"frameId":"T1","loaderId":"L1","name":"load","timestamp":3.3},"sessionId":"S1"}"#,
            r#"{"method":"Page.lifecycleEvent","params":{"frameId":"CHILD","loaderId":"L9","name":"init","timestamp":3.4},"sessionId":"S1"}"#,
        ] {
            t.feed(f, &mut j, NOW);
        }
        assert_eq!(j.pages[0].load, Load::Complete);
        t.feed(r#"{"method":"Page.lifecycleEvent","params":{"frameId":"T1","loaderId":"L2","name":"init","timestamp":9.0},"sessionId":"S1"}"#, &mut j, NOW);
        assert_eq!(j.pages[0].load, Load::Loading, "a new navigation starts over");
    }

    #[test]
    fn frames_of_other_sites_and_workers_are_watched_too() {
        let (mut t, mut j, _) = opened();
        let child = r#"{"method":"Target.attachedToTarget","params":{"sessionId":"S2","targetInfo":{"targetId":"F1","type":"iframe","title":"","url":"https://ads.example/"},"waitingForDebugger":true},"sessionId":"S1"}"#;
        let m = methods(&t.feed(child, &mut j, NOW));
        let names: Vec<&str> = m.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Runtime.enable", "Log.enable", "Page.enable", "Network.enable", "Target.setAutoAttach", "Runtime.runIfWaitingForDebugger"]);
        assert!(m.iter().all(|(_, s)| s.as_deref() == Some("S2")));
        let worker = r#"{"method":"Target.attachedToTarget","params":{"sessionId":"S3","targetInfo":{"targetId":"W1","type":"worker","url":"http://localhost:8000/w.js"},"waitingForDebugger":false},"sessionId":"S1"}"#;
        let names: Vec<String> = methods(&t.feed(worker, &mut j, NOW)).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Runtime.enable", "Network.enable"]);
        assert_eq!(j.pages.len(), 1, "frames and workers are not tabs");
        // An iframe's load events leave the tab's state alone.
        t.feed(r#"{"method":"Page.loadEventFired","params":{},"sessionId":"S2"}"#, &mut j, NOW);
        assert_eq!(j.pages[0].load, Load::Unknown);
    }

    #[test]
    fn closed_tabs_and_detached_sessions() {
        let (mut t, mut j, _) = opened();
        t.feed(r#"{"method":"Target.detachedFromTarget","params":{"sessionId":"S1","targetId":"T1"}}"#, &mut j, NOW);
        t.feed(r#"{"method":"Target.targetDestroyed","params":{"targetId":"T1"}}"#, &mut j, NOW);
        assert!(j.active().is_none());
        assert!(t.sessions.is_empty());
        // A message of a session we no longer know is still kept, without a page.
        t.feed(r#"{"method":"Runtime.consoleAPICalled","params":{"type":"warning","args":[{"type":"string","value":"late"}],"timestamp":1},"sessionId":"S1"}"#, &mut j, NOW);
        let e = j.console.iter().next().unwrap();
        assert_eq!((e.level, e.page.as_str(), e.at_ms), (Level::Warning, "", NOW), "a timestamp far from our clock is replaced");
    }

    #[test]
    fn junk_and_answers_change_nothing() {
        let (mut t, mut j) = (Tracker::new(), Journal::new(NOW));
        for f in ["", "not json", r#"{"id":3,"error":{"code":-32601,"message":"'Log.enable' wasn't found"}}"#, r#"{"method":"Some.event","params":{}}"#] {
            assert!(t.feed(f, &mut j, NOW).is_empty());
        }
        assert_eq!(j.last_seq(), 0);
    }

    #[test]
    fn requests_in_flight_are_bounded() {
        let mut t = Tracker::new();
        for i in 0..IN_FLIGHT + 10 {
            t.remember(format!("R{i}"), "GET".into(), "u".into());
        }
        assert_eq!((t.requests.len(), t.order.len()), (IN_FLIGHT, IN_FLIGHT));
        assert!(!t.requests.contains_key("R0"));
    }

    #[test]
    fn console_arguments_read_like_devtools() {
        assert_eq!(remote(&json!({ "type": "string", "value": "a b" })), "a b");
        assert_eq!(remote(&json!({ "type": "boolean", "value": true })), "true");
        assert_eq!(remote(&json!({ "type": "object", "subtype": "null", "value": null })), "null");
        assert_eq!(remote(&json!({ "type": "undefined" })), "undefined");
        assert_eq!(remote(&json!({ "type": "number", "unserializableValue": "NaN", "description": "NaN" })), "NaN");
        assert_eq!(remote(&json!({ "type": "object", "className": "Array", "description": "Array(3)" })), "Array(3)");
        assert_eq!(cut(&"я".repeat(MAX_TEXT + 5)).chars().count(), MAX_TEXT + 1);
    }
}
