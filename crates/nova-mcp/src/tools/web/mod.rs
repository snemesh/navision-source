// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A test browser (Google Chrome or Chromium) opened as an ordinary window
//! on the user's desktop: what its DevTools see — console messages,
//! uncaught exceptions, failed requests and error responses, its tabs and
//! how far they loaded — and acting in its page through them: go to an
//! address, read the page as lines, click and fill elements by their
//! @number or words, one call each (`docs/system-brain/hands.md`, rule 7).
//! No script of the agent's runs in the page: only NovaOS's own reading
//! of it (`page.js`) and the browser's own input.
//!
//! - [`eyes`]: the open browser and the last one's journal; a test
//!   session's [`crate::tools::test::Witness`].
//! - [`act`]: the page's acts, and when to act as a person.
//! - [`driver`]: one tab driven through DevTools for a call.
//! - [`human`]: a person's rhythm for the browser's own input.
//! - [`launch`]: which program, its throwaway profile, its command line.
//! - [`signin`]: a copy of the user's sign-ins for it, when asked for.
//! - [`client`]: the DevTools websocket, read on a thread of its own.
//! - [`cdp`]: DevTools frames → journal entries and commands (pure).
//! - [`journal`]: bounded rings of what was seen, and queries (pure).
//! - [`report`]: the section of a test session's report (pure).
//! - [`watch`]: waiting for a file in a folder, bounded (inotify).
//! - [`window`]: the browser's window, and what covers it.

mod act;
mod cdp;
mod client;
mod driver;
mod eyes;
mod human;
mod journal;
mod launch;
mod report;
mod signin;
pub(crate) mod watch;
mod window;

pub use eyes::Eyes;

use super::{input::Input, text, Tool, ToolSet};
use journal::{ConsoleEntry, Journal, Level, NetEntry};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Entries a call lists unless told otherwise, and at most.
const LIMIT: (u64, u64) = (50, 500);

pub struct Web {
    eyes: Arc<Eyes>,
    /// For the manner: at once, or as a person.
    hands: Arc<Input>,
    /// Where the browser's own pointer was left, viewport CSS pixels.
    pointer: Mutex<(f64, f64)>,
}

impl Web {
    pub fn new(eyes: Arc<Eyes>, hands: Arc<Input>) -> Self {
        Self { eyes, hands, pointer: Mutex::new((0.0, 0.0)) }
    }

    fn acts(&self) -> act::Acts<'_> {
        act::Acts { eyes: &self.eyes, manner: self.hands.manner(), pointer: &self.pointer }
    }
}

const NONE: &str = "No test browser has been opened: browser_open one.";
const HANDS: &str = "Act in its page in one call each: browser_go (an address), browser_read (the page as lines, elements with @numbers), browser_click and browser_fill (by @number, words or a CSS selector) — each answers with the page as it is after. It is also an ordinary window on the user's desktop, for the hands when a test session wants a person's eyes. web_console, web_network and web_page tell what a developer would see in DevTools; a test session's report gets a section with the errors by itself. browser_close when done.";
const PROFILE: &str = "test (default): an empty profile; user: a copy of the user's own sign-ins from their Chrome, only when the user \
    asked to use a site under their account";
const PACE: &str = "human (a person's pointer path and typing rhythm) or instant; left out: a person's on sites out there and \
    whenever work_mode is human, at once on localhost, .test and files or when work_mode work was asked for";

impl ToolSet for Web {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("browser_go", "Go to an address in the test browser and read the page when it settled: address, title, the elements to click \
                or fill with their @numbers, the text. Opens the test browser first if none is open (as browser_open). One \
                call for «open the site X». The test browser has a throwaway profile without the user's logins; when the user asks \
                for a site under their own account (their mail, LinkedIn, a bank), give profile user: it opens with a copy of their \
                Chrome's sign-ins. What you do there is done as the user: send, post, buy or change only after they said yes to it.")
                .arg("url", "string", "The address, e.g. example.com or http://localhost:3000/")
                .optional("browser", "string", "When it opens one: chrome (default) or chromium")
                .optional("profile", "string", PROFILE)
                .json(),
            Tool::new("browser_read", "The test browser's page as lines: address, title, the elements a person can use (links, buttons, fields, \
                checkboxes, tabs…) each with its @number, kind, words, value and where a link goes; then the page's text.")
                .optional("items", "integer", "Elements at most (80 by default)")
                .optional("text", "integer", "Characters of text at most (3000 by default; 0: none)")
                .read_only()
                .json(),
            Tool::new("browser_click", "Click an element of the test browser's page: by its @number from browser_read, its words, or a CSS selector; \
                several fitting the words equally are listed to choose by @number. The browser's own input (trusted events), \
                scrolled into view first. Waits for the page to settle and answers with the page as it is now.")
                .optional("ref", "string", "Its @number from browser_read (e.g. @12)")
                .optional("text", "string", "Its words (a button's or link's text, aria-label, title)")
                .optional("selector", "string", "A CSS selector")
                .optional("pace", "string", PACE)
                .json(),
            Tool::new("browser_fill", "Put text into a field of the test browser's page (what it held is replaced), or choose an option of a select \
                by its words: the field by its @number, the words of its label, placeholder or name, or a CSS selector; \
                submit: true presses Enter after. Answers with the page as it is after.")
                .arg("value", "string", "The text, or the option to choose")
                .optional("ref", "string", "Its @number from browser_read")
                .optional("text", "string", "Words of its label, placeholder or name")
                .optional("selector", "string", "A CSS selector")
                .optional("submit", "boolean", "Press Enter after")
                .optional("pace", "string", PACE)
                .json(),
            Tool::new("browser_open", "Open a test browser (Google Chrome, or Chromium) at an address, inside the configured testing desktop (opened \
                automatically), brought to the front there, and watch its DevTools: console, exceptions, network errors. browser_go does \
                this and reads the page in one call. One test browser at a time. Its profile is thrown away on browser_close: empty by \
                default (no data, no logins of the user's); with profile user, a copy of the user's own Chrome sign-ins (cookies, saved \
                logins, site storage), for a site the user asked to open under their account — nothing goes back into their Chrome.")
                .arg("url", "string", "The address, e.g. http://localhost:3000/ or example.com")
                .optional("browser", "string", "chrome (default; Chromium when Chrome is not installed) or chromium")
                .optional("profile", "string", PROFILE)
                .json(),
            Tool::new("browser_close", "Close the test browser and remove its throwaway profile. What it saw stays readable with web_console and web_network until the next browser_open.").json(),
            Tool::new("web_console", "What the test browser's console showed: console.error/warn/log of the pages, uncaught exceptions and the browser's own messages (failed loads, security), with the time since the browser opened, the code's place and the page. Newest last; since gives the ones after an earlier answer's next_since.")
                .optional("since", "integer", "Only entries after this number (next_since of an earlier answer)")
                .optional("level", "string", "The least serious to show: error, warning, info or debug (default: all)")
                .optional("limit", "integer", "How many at most (default 50, up to 500)")
                .read_only()
                .json(),
            Tool::new("web_network", "Requests of the test browser: by default only the ones that failed (refused, blocked, canceled) or got an error response (4xx, 5xx), with method, address, result, kind and time since the browser opened. failed_only false lists every finished request.")
                .optional("since", "integer", "Only entries after this number (next_since of an earlier answer)")
                .optional("failed_only", "boolean", "true (default): failures and error responses; false: every request")
                .optional("limit", "integer", "How many at most (default 50, up to 500)")
                .read_only()
                .json(),
            Tool::new("web_page", "The test browser's tabs: address, title and how far the page loaded (loading, interactive, complete); the one in front is a guess — the tab with the latest news, as DevTools do not say which has focus. Also where its window is: on top, or under the user's windows (then focus_window brings it up before you use the hands).").read_only().json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "browser_open" => self.open(args),
            "browser_go" => self.acts().go(args),
            "browser_read" => self.acts().read(args),
            "browser_click" => self.acts().click(args),
            "browser_fill" => self.acts().fill(args),
            "browser_close" => self.close(),
            "web_console" => self.console(args),
            "web_network" => self.network(args),
            "web_page" => self.page(),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// How a browser with a copy of the user's sign-ins is told: whose
/// accounts it acts on, and that nothing goes back.
fn signed_in_words(t: &signin::Taken) -> String {
    let skipped = match t.skipped.len() {
        0 => String::new(),
        n => format!("; {n} site store(s) too big to copy were left out, a site using them may ask to sign in"),
    };
    format!(
        "with a copy of the user's sign-ins from their Chrome profile «{}» ({} files, {} KB{skipped}). Pages there open under the user's \
         own accounts: send, post, buy, delete or change settings only after the user said yes to exactly that. The copy is removed on \
         browser_close; nothing goes back into their Chrome",
        t.profile,
        t.files,
        t.bytes / 1024
    )
}

impl Web {
    fn open(&self, args: &Value) -> Result<String, String> {
        let url = args["url"].as_str().ok_or("url must be text: the address to open")?;
        let browser = match &args["browser"] {
            Value::Null => "chrome",
            Value::String(b) => b.as_str(),
            _ => return Err("browser must be text: chrome or chromium".into()),
        };
        let o = self.eyes.open(browser, url, signin::Profile::parse(&args["profile"])?)?;
        let tab = o.tab.map_or("its first tab is not followed yet (web_page tells)".to_string(), |t| format!("tab: {t}"));
        let window = o.window.map_or(" Its window was not seen to open: find it with windows.".to_string(), |id| format!(" Its window {id} is in front."));
        let swept = if o.swept > 0 { format!(" Removed {} profile(s) of test browsers that were gone.", o.swept) } else { String::new() };
        let profile = match &o.signed_in {
            Some(t) => format!("{}. Its profile folder is `{}`", signed_in_words(t), o.profile.display()),
            None => format!("with a throwaway profile `{}`", o.profile.display()),
        };
        Ok(format!("{} is open {profile}, DevTools on port {}; {tab}.{window}{swept}\n{HANDS}", o.name, o.port))
    }

    fn close(&self) -> Result<String, String> {
        let c = self.eyes.close()?;
        let how = match (c.gone_before, c.ended) {
            (true, _) => "had closed already",
            (false, None) => "is closed",
            (false, Some(crate::process::Ended::Stuck)) => "did not close when asked and does not exit even after SIGKILL",
            (false, Some(_)) => "did not close when asked and was ended (SIGTERM, then SIGKILL if need be)",
        };
        let profile = if c.profile_removed { "its profile is removed".to_string() } else { format!("its profile `{}` is still in use and will be removed by the next browser_open", c.profile.display()) };
        Ok(format!("{} {how}; {profile}. web_console and web_network still show what it saw.", c.name))
    }

    fn journal(&self) -> Result<(Arc<client::Shared>, &'static str), String> {
        let (shared, open) = self.eyes.journal().ok_or(NONE)?;
        Ok((shared, if open { "" } else { " (the browser is closed: this is what it saw)" }))
    }

    fn console(&self, args: &Value) -> Result<String, String> {
        let (since, limit) = (since(args)?, limit(args)?);
        let level = match &args["level"] {
            Value::Null => Level::Debug,
            Value::String(l) => Level::parse(l).ok_or(format!("level is error, warning, info or debug, not {l}"))?,
            _ => return Err("level must be text".into()),
        };
        let (shared, closed) = self.journal()?;
        let j = shared.journal();
        let picked = j.console_since(since, level, limit);
        let kept = j.console.len();
        let lines: Vec<String> = picked.iter().map(|e| console_line(&j, e)).collect();
        Ok(listing("console entries", &lines, kept, j.console.dropped(), j.last_seq(), closed))
    }

    fn network(&self, args: &Value) -> Result<String, String> {
        let (since, limit) = (since(args)?, limit(args)?);
        let failed_only = match &args["failed_only"] {
            Value::Null => true,
            Value::Bool(b) => *b,
            _ => return Err("failed_only must be true or false".into()),
        };
        let (shared, closed) = self.journal()?;
        let j = shared.journal();
        let picked = j.network_since(since, failed_only, limit);
        let ring = if failed_only { &j.failures } else { &j.traffic };
        let lines: Vec<String> = picked.iter().map(|e| net_line(&j, e)).collect();
        let what = if failed_only { "failed requests and error responses" } else { "requests" };
        Ok(listing(what, &lines, ring.len(), ring.dropped(), j.last_seq(), closed))
    }

    fn page(&self) -> Result<String, String> {
        let (shared, closed) = self.journal()?;
        // Before the journal is locked: `describe` locks the open browser's
        // journal too, and a lock taken twice on one thread never opens.
        let open = self.eyes.describe();
        // Asks the compositor: before the lock too, so the DevTools thread
        // never waits on it.
        let standing = open.as_ref().and_then(|o| o.window).and_then(|id| self.eyes.standing(id));
        let j = shared.journal();
        let mut out = match open {
            Some(o) => {
                let whose = if o.user { " (a copy of the user's sign-ins: acting there is acting as the user)" } else { "" };
                format!("{}, DevTools on port {}, profile `{}`{whose}, open for {}.\n", o.name, o.port, o.profile.display(), since_open(&j, client::now_ms()))
            }
            None => format!("The test browser is closed{}.\n", j.ended.as_ref().map_or(String::new(), |(_, why)| format!(": {why}"))),
        };
        let front = j.active().map(|p| p.target.clone());
        let tabs: Vec<_> = j.pages.iter().filter(|p| !p.closed).collect();
        if tabs.is_empty() {
            out.push_str("No tabs.");
        }
        for p in tabs {
            let mark = if front.as_deref() == Some(p.target.as_str()) { "front (probably)" } else { "tab" };
            let title = if p.title.is_empty() || p.title == p.url { String::new() } else { format!(" «{}»", p.title) };
            out.push_str(&format!("- {mark}: {}{title}, load: {}\n", p.url, p.load.name()));
        }
        if let Some(s) = standing {
            out.push_str(&s);
            out.push('\n');
        }
        out.push_str(closed);
        Ok(out.trim_end().to_string())
    }
}

fn since(args: &Value) -> Result<Option<u64>, String> {
    match &args["since"] {
        Value::Null => Ok(None),
        v => v.as_u64().map(Some).ok_or_else(|| "since must be a whole number (next_since of an earlier answer)".into()),
    }
}

fn limit(args: &Value) -> Result<usize, String> {
    match &args["limit"] {
        Value::Null => Ok(LIMIT.0 as usize),
        v => v.as_u64().filter(|&n| n >= 1).map(|n| n.min(LIMIT.1) as usize).ok_or_else(|| "limit must be a whole number from 1".into()),
    }
}

/// `+01:02.3` since the browser opened.
fn stamp(j: &Journal, at_ms: u64) -> String {
    let ms = at_ms.saturating_sub(j.opened_ms);
    format!("+{:02}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms % 1000 / 100)
}

fn since_open(j: &Journal, now: u64) -> String {
    let s = now.saturating_sub(j.opened_ms) / 1000;
    if s >= 60 {
        format!("{} min {:02} s", s / 60, s % 60)
    } else {
        format!("{s} s")
    }
}

fn console_line(j: &Journal, e: &ConsoleEntry) -> String {
    let place = e.place.as_deref().map_or(String::new(), |p| format!(" — {p}"));
    let page = if e.page.is_empty() { String::new() } else { format!(" (page {})", e.page) };
    format!("#{} {} {} [{}] {}{place}{page}", e.seq, stamp(j, e.at_ms), e.level.name(), e.source.name(), e.text)
}

fn net_line(j: &Journal, e: &NetEntry) -> String {
    let method = e.method.as_deref().map_or(String::new(), |m| format!("{m} "));
    let kind = e.kind.as_deref().map_or(String::new(), |k| format!(" [{k}]"));
    format!("#{} {} {} {method}{}{kind}", e.seq, stamp(j, e.at_ms), e.result(), e.url)
}

fn listing(what: &str, lines: &[String], kept: usize, dropped: u64, last: u64, closed: &str) -> String {
    let dropped = if dropped > 0 { format!(", {dropped} older ones dropped") } else { String::new() };
    let head = format!("{} {what} shown ({kept} kept{dropped}); next_since: {last}{closed}.", lines.len());
    if lines.is_empty() {
        head
    } else {
        format!("{head}\n{}", lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set() -> Web {
        Web::new(Arc::new(Eyes::new(Box::new(launch::Nova), std::env::temp_dir().join("nova-mcp-web-unused"))), Arc::default())
    }

    #[test]
    fn eyes_only_look_and_acts_go_through_devtools() {
        let tools = set().tools();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["browser_go", "browser_read", "browser_click", "browser_fill", "browser_open", "browser_close", "web_console", "web_network", "web_page"]);
        for t in &tools {
            let looks = t["name"].as_str().unwrap().starts_with("web_") || t["name"] == "browser_read";
            assert_eq!(t["annotations"]["readOnlyHint"] == true, looks, "{t}");
        }
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["url"]));
        let err = set().call("browser_click", &json!({ "text": "OK" })).unwrap().unwrap_err();
        assert!(err.contains("browser_go"), "{err}");
    }

    #[test]
    fn without_a_browser_they_say_so() {
        let w = set();
        for tool in ["web_console", "web_network", "web_page"] {
            assert!(w.call(tool, &json!({})).unwrap().unwrap_err().contains("browser_open"), "{tool}");
        }
        assert!(w.call("browser_close", &json!({})).unwrap().is_err());
        assert!(w.call("click", &json!({})).is_none());
    }

    /// A browser that is only DevTools: a websocket on a free port with one
    /// tab, written into the profile as Chrome would.
    struct Fake {
        port: u16,
    }

    impl launch::Launcher for Fake {
        fn launch(&self, argv: &[String]) -> Result<(), String> {
            let dir = argv.iter().find_map(|a| a.strip_prefix("--user-data-dir=")).unwrap();
            std::fs::write(std::path::Path::new(dir).join("DevToolsActivePort"), format!("{}\n/devtools/browser/fake\n", self.port)).unwrap();
            Ok(())
        }
    }

    /// Follows the first connection (one tab, then silence); the second is
    /// `Browser.close`, which ends both.
    fn devtools(listener: std::net::TcpListener) {
        use tungstenite::Message;
        let (first, _) = listener.accept().unwrap();
        let cut = first.try_clone().unwrap();
        let mut ws = tungstenite::accept(first).unwrap();
        ws.read().unwrap();
        let tab = json!({ "method": "Target.targetCreated", "params": { "targetInfo": { "type": "page", "targetId": "T1", "url": "https://otter.ai/unsubscribe", "title": "Unsubscribe" } } });
        ws.send(Message::text(tab.to_string())).unwrap();
        std::thread::spawn(move || while ws.read().is_ok() {});
        let (second, _) = listener.accept().unwrap();
        let mut close = tungstenite::accept(second).unwrap();
        close.read().unwrap();
        let _ = cut.shutdown(std::net::Shutdown::Both);
    }

    #[test]
    fn web_page_answers_while_a_browser_is_open() {
        if launch::program("chrome").is_err() {
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || devtools(listener));
        let root = std::env::temp_dir().join(format!("nova-mcp-web-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let w = Arc::new(Web::new(Arc::new(Eyes::new(Box::new(Fake { port }), root.clone())), Arc::default()));
        w.call("browser_open", &json!({ "url": "https://otter.ai/" })).unwrap().unwrap();
        // On a thread: the deadlock this guards against never returns.
        let (tx, rx) = std::sync::mpsc::channel();
        let page = w.clone();
        std::thread::spawn(move || tx.send(page.call("web_page", &json!({})).unwrap()).unwrap());
        let answer = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("web_page answers").unwrap();
        let said = answer[0]["text"].as_str().unwrap();
        assert!(said.contains("DevTools on port") && said.contains("https://otter.ai/unsubscribe «Unsubscribe»"), "{said}");
        w.call("browser_close", &json!({})).unwrap().unwrap();
        server.join().unwrap();
        let said = w.call("web_page", &json!({})).unwrap().unwrap()[0]["text"].as_str().unwrap().to_string();
        assert!(said.starts_with("The test browser is closed"), "{said}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A desktop where the browser's window 18 opens and Помощник (19) then
    /// covers it; what is brought to the front is noted.
    #[derive(Default)]
    struct Desk {
        fronted: std::sync::Mutex<Vec<u64>>,
    }

    fn shown(id: u64, app: &str, x: f32) -> nova_ipc::WindowInfo {
        let mut w: nova_ipc::WindowInfo = serde_json::from_value(json!({
            "id": id, "title": app, "app_id": app, "workspace": 1, "frame": { "x": x, "y": 100.0, "w": 1500.0, "h": 800.0 },
            "focused": false, "maximized": false, "builtin": false, "output": "HDMI-A-1"
        }))
        .unwrap();
        w.pid = None;
        w
    }

    struct Opening(Option<nova_ipc::WindowInfo>);

    impl window::Arrivals for Opening {
        fn next(&mut self, _: std::time::Duration) -> Option<nova_ipc::WindowInfo> {
            self.0.take()
        }
    }

    impl window::Screen for Arc<Desk> {
        fn watch(&self) -> Result<Box<dyn window::Arrivals>, String> {
            Ok(Box::new(Opening(Some(shown(18, "google-chrome", 900.0)))))
        }
        fn windows(&self) -> Result<(Vec<nova_ipc::WindowInfo>, Vec<nova_ipc::OutputInfo>), String> {
            Ok((vec![shown(18, "google-chrome", 900.0), shown(19, "nova-brain", 600.0)], Vec::new()))
        }
        fn front(&self, id: u64) -> Result<(), String> {
            self.fronted.lock().unwrap().push(id);
            Ok(())
        }
    }

    #[test]
    fn its_window_comes_to_the_front_and_the_agent_hears_when_it_is_covered() {
        if launch::program("chrome").is_err() {
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || devtools(listener));
        let root = std::env::temp_dir().join(format!("nova-mcp-web-front-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let desk = Arc::new(Desk::default());
        let eyes = Eyes::new(Box::new(Fake { port }), root.clone()).on(Box::new(desk.clone()));
        let w = Web::new(Arc::new(eyes), Arc::default());
        let said = w.call("browser_open", &json!({ "url": "https://otter.ai/" })).unwrap().unwrap()[0]["text"].as_str().unwrap().to_string();
        assert!(said.contains("Its window 18 is in front."), "{said}");
        assert_eq!(*desk.fronted.lock().unwrap(), vec![18]);
        let said = w.call("web_page", &json!({})).unwrap().unwrap()[0]["text"].as_str().unwrap().to_string();
        assert!(said.contains("Its window 18 is under «nova-brain» (nova-brain): focus_window 18"), "{said}");
        w.call("browser_close", &json!({})).unwrap().unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn arguments_are_checked() {
        let w = set();
        for (tool, args) in [
            ("browser_open", json!({})),
            ("browser_open", json!({ "url": "http://x/", "browser": 3 })),
            ("browser_open", json!({ "url": "-x" })),
            ("web_console", json!({ "level": "loud" })),
            ("web_console", json!({ "since": -1 })),
            ("web_network", json!({ "failed_only": "yes" })),
            ("web_network", json!({ "limit": 0 })),
        ] {
            assert!(w.call(tool, &args).unwrap().is_err(), "{tool} {args}");
        }
        assert_eq!(limit(&json!({ "limit": 9000 })).unwrap(), 500);
    }

    #[test]
    fn lines_read_well() {
        let mut j = Journal::new(1_000_000);
        j.console(ConsoleEntry { seq: 0, at_ms: 1_063_250, level: Level::Error, source: journal::Source::Exception, text: "Uncaught Error: x".into(), place: Some("http://a/app.js:3".into()), page: "http://a/".into() });
        let e = j.console.iter().next().unwrap();
        assert_eq!(console_line(&j, e), "#1 +01:03.2 error [exception] Uncaught Error: x — http://a/app.js:3 (page http://a/)");
        j.network(NetEntry { seq: 0, at_ms: 1_000_500, method: Some("GET".into()), url: "http://a/x.json".into(), status: Some(404), status_text: "Not Found".into(), failure: None, canceled: false, kind: Some("Fetch".into()), page: String::new() });
        let n = j.failures.iter().next().unwrap();
        assert_eq!(net_line(&j, n), "#2 +00:00.5 404 Not Found GET http://a/x.json [Fetch]");
        assert_eq!(listing("requests", &[], 0, 0, 2, ""), "0 requests shown (0 kept); next_since: 2.");
        assert_eq!(listing("x", &["a".into()], 600, 100, 9, " (closed)"), "1 x shown (600 kept, 100 older ones dropped); next_since: 9 (closed).\na");
    }
}
