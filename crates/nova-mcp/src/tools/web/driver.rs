// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One tab of the test browser driven through DevTools, on a connection of
//! its own for the length of a tool call: go to an address, read the page,
//! aim at an element, click it, type, press a key, wait for the page to
//! settle. The browser's own input (`Input.*`), so the page gets trusted
//! events; at a person's rhythm ([`super::human`]) or at once.

use super::human::{self, Dice};
use nova_devtools::Session;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// What nova-mcp asks of a page: an object of functions (`page.js`).
const LIB: &str = include_str!("page.js");

/// How long the DOM must stay still for a page to count as settled.
const QUIET_MS: u64 = 300;
/// One wait inside the page at most: under the DevTools answer limit
/// (`nova_devtools::TALK`, 5 s), so a busy page is told as busy, not as a
/// browser that does not answer.
const CAP_MS: u64 = 4000;
/// How long a navigation is waited for: past it the page is told as still
/// loading (a slow site), and the agent reads it again when it needs to.
const NAV_LIMIT: Duration = Duration::from_secs(20);
/// Between tries while a navigation replaces the page's context.
const NAV_LOOK: Duration = Duration::from_millis(150);

/// An element aimed at: its line, number and centre in the viewport (CSS pixels).
#[derive(Debug, Clone, PartialEq)]
pub struct Aim {
    pub line: String,
    pub reference: String,
    pub field: bool,
    pub x: f64,
    pub y: f64,
}

pub struct Driver {
    session: Session,
}

impl Driver {
    /// The tab `target` of the browser whose DevTools listen on `port`.
    pub fn open(port: u16, target: &str) -> Result<Self, String> {
        Ok(Self { session: Session::open(port, &format!("/devtools/page/{target}"))? })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.session.call(None, method, params)
    }

    /// The value of `LIB.<call>` in the page.
    fn lib(&mut self, call: &str, wait: bool) -> Result<Value, String> {
        let r = self.call("Runtime.evaluate", json!({ "expression": format!("({LIB}).{call}"), "returnByValue": true, "awaitPromise": wait }))?;
        if let Some(e) = r.get("exceptionDetails") {
            let why = e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("an exception");
            return Err(format!("the page threw: {why}"));
        }
        Ok(r["result"]["value"].clone())
    }

    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        let r = self.call("Page.navigate", json!({ "url": url }))?;
        match r["errorText"].as_str().filter(|e| !e.is_empty()) {
            Some(e) => Err(format!("{url} did not open: {e}")),
            None => Ok(()),
        }
    }

    /// Wait for the page to load and its DOM to stay still → a few words;
    /// a navigation under way (its context replaced) is waited through.
    pub fn settle(&mut self) -> String {
        let start = Instant::now();
        loop {
            match self.lib(&format!("settle({QUIET_MS}, {CAP_MS})"), true) {
                Ok(v) if v["quiet"] == true => return format!("settled in {} ms", start.elapsed().as_millis()),
                Ok(_) => return format!("still changing after {} s (a live page, or still loading)", start.elapsed().as_secs()),
                Err(_) if start.elapsed() < NAV_LIMIT => std::thread::sleep(NAV_LOOK),
                Err(e) => return format!("not settled after {} s: {e}", NAV_LIMIT.as_secs()),
            }
        }
    }

    /// The page in lines: address, title, usable elements, text.
    pub fn read(&mut self, items: usize, chars: usize) -> Result<String, String> {
        let v = self.lib(&format!("read({items}, {chars})"), false)?;
        let list: Vec<&str> = v["items"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let total = v["total"].as_u64().unwrap_or(0) as usize;
        let mut out = format!("{} «{}»\n", v["url"].as_str().unwrap_or("?"), v["title"].as_str().unwrap_or(""));
        if list.is_empty() {
            out.push_str("Nothing to click or fill is shown.\n");
        } else {
            let more = if total > list.len() { format!(" of {total}: browser_read with more items") } else { String::new() };
            out.push_str(&format!("Usable elements ({}{more}):\n", list.len()));
            for l in list {
                out.push_str("  ");
                out.push_str(l);
                out.push('\n');
            }
        }
        if let Some(t) = v["text"].as_str().filter(|t| !t.is_empty()) {
            out.push_str("Text: ");
            out.push_str(t);
            out.push('\n');
        }
        Ok(out)
    }

    /// The element `query` names (`{ref}`, `{selector}` or `{text, field?}`).
    pub fn aim(&mut self, query: &Value) -> Result<Aim, String> {
        let v = self.lib(&format!("aim({query})"), false)?;
        if let Some(e) = v["error"].as_str() {
            let candidates: Vec<&str> = v["candidates"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            return Err(match candidates.is_empty() {
                true => format!("{e}: browser_read lists what there is"),
                false => format!("{e}; act on one by its @number:\n  {}", candidates.join("\n  ")),
            });
        }
        Ok(Aim {
            line: v["line"].as_str().unwrap_or("").to_string(),
            reference: v["ref"].as_str().unwrap_or("").to_string(),
            field: v["field"] == true,
            x: v["x"].as_f64().ok_or("the element has no place on the page")?,
            y: v["y"].as_f64().ok_or("the element has no place on the page")?,
        })
    }

    fn mouse(&mut self, kind: &str, x: f64, y: f64) -> Result<(), String> {
        let mut p = json!({ "type": kind, "x": x, "y": y });
        if kind != "mouseMoved" {
            p["button"] = json!("left");
            p["clickCount"] = json!(1);
        }
        self.call("Input.dispatchMouseEvent", p).map(|_| ())
    }

    /// Click at `to` (viewport CSS pixels); a person's way there from
    /// `from` when `dice` is given → where the pointer is now.
    pub fn click(&mut self, from: (f64, f64), to: (f64, f64), dice: Option<&mut Dice>) -> Result<(f64, f64), String> {
        if let Some(d) = dice {
            for s in human::path(from, to, 24.0, d) {
                std::thread::sleep(Duration::from_millis(s.wait_ms));
                self.mouse("mouseMoved", s.x, s.y)?;
            }
            std::thread::sleep(Duration::from_millis(d.between(60.0, 160.0) as u64));
        } else {
            self.mouse("mouseMoved", to.0, to.1)?;
        }
        self.mouse("mousePressed", to.0, to.1)?;
        self.mouse("mouseReleased", to.0, to.1)?;
        Ok(to)
    }

    /// Focus field `reference` and select what it holds.
    pub fn focus(&mut self, reference: &str) -> Result<(), String> {
        match self.lib(&format!("focus({})", json!(reference)), false)? {
            Value::Bool(true) => Ok(()),
            _ => Err(format!("{reference} is gone from the page")),
        }
    }

    /// Choose an option of a `<select>` → `None` when it is no select.
    pub fn choose(&mut self, reference: &str, value: &str) -> Result<Option<String>, String> {
        match self.lib(&format!("choose({}, {})", json!(reference), json!(value)), false)? {
            Value::Null => Ok(None),
            Value::String(chosen) => Ok(Some(chosen)),
            Value::Array(options) => {
                let there: Vec<&str> = options.iter().filter_map(Value::as_str).collect();
                Err(format!("no option «{value}»; there are: {}", there.join(", ")))
            }
            other => Err(format!("unexpected answer {other}")),
        }
    }

    /// Type `text` where the focus is: at once, or key by key as a person.
    pub fn type_text(&mut self, text: &str, dice: Option<&mut Dice>) -> Result<(), String> {
        let Some(d) = dice else { return self.call("Input.insertText", json!({ "text": text })).map(|_| ()) };
        for (c, wait) in human::keys(text, d) {
            std::thread::sleep(Duration::from_millis(wait));
            let s = c.to_string();
            self.call("Input.dispatchKeyEvent", json!({ "type": "keyDown", "text": s, "unmodifiedText": s, "key": s }))?;
            self.call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": s }))?;
        }
        Ok(())
    }

    /// Press Enter where the focus is.
    pub fn enter(&mut self) -> Result<(), String> {
        let key = |kind: &str| json!({ "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13 });
        let mut down = key("keyDown");
        down["text"] = json!("\r");
        self.call("Input.dispatchKeyEvent", down)?;
        self.call("Input.dispatchKeyEvent", key("keyUp"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_page_library_is_one_expression_with_its_functions() {
        let lib = super::LIB.trim();
        assert!(lib.starts_with("(() => {") || lib.lines().any(|l| l.starts_with("(() => {")), "an expression the driver can call");
        assert!(lib.ends_with("})()"));
        for f in ["read(max, chars)", "aim(q)", "focus(ref)", "choose(ref, value)", "settle(quietMs, capMs)"] {
            assert!(lib.contains(f), "{f}");
        }
    }
}
