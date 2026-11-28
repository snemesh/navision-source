// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Acting in the test browser's page through DevTools, one call each:
//! `browser_go` (an address, the browser opened if need be), `browser_read`
//! (the page as lines: elements with their @numbers, then the text),
//! `browser_click` and `browser_fill` (an element by @number, words or a
//! CSS selector). Each waits for the page to settle and answers with the
//! page as it is now — no screenshot needed.
//!
//! The rhythm: a person's ([`super::human`]) on sites out there, which may
//! tell a script from a person, and whenever the manner is a person's (a
//! test session, a recording, `work_mode human`); at once on the developer's
//! own pages (localhost, `.test`, files) and when work was asked for.

use super::{
    driver::{Aim, Driver},
    human::Dice,
    signin::Profile,
    Eyes,
};
use crate::tools::manner::{Manner, Mode};
use serde_json::{json, Value};
use std::sync::Mutex;

/// Elements and text a page is told with after an act, and by default.
const AFTER: (usize, usize) = (40, 1500);
const READ: (usize, usize) = (80, 3000);
/// How long a browser just opened may take to start loading its address:
/// Chrome commits the first navigation within a second even on a slow
/// site (the response itself is waited for by the page's settle); this
/// only skips the `about:blank` before it.
const OPEN_NAV: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether `url` is the developer's own: this machine or a test name.
pub fn local(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if ["file:", "data:", "about:", "chrome:", "chrome-extension:"].iter().any(|s| lower.starts_with(s)) {
        return true;
    }
    let rest = lower.split_once("://").map_or(lower.as_str(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    let named = [".localhost", ".test", ".local"].iter().any(|t| host.ends_with(t));
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0") || host.starts_with("127.") || named
}

/// Whether to act as a person: asked by the call (`pace`), else by the
/// manner, else by where the page is.
pub fn as_person(pace: Option<&str>, manner: &Manner, url: &str) -> Result<bool, String> {
    match pace {
        Some("human") => return Ok(true),
        Some("instant" | "fast") => return Ok(false),
        Some(other) => return Err(format!("pace is human or instant, not {other}")),
        None => {}
    }
    Ok(match (manner.mode(), manner.asked()) {
        (Mode::Human, _) => true,
        (Mode::Work, Some(Mode::Work)) => false,
        (Mode::Work, _) => !local(url),
    })
}

/// The page's acts, over the eyes' browser.
pub struct Acts<'a> {
    pub eyes: &'a Eyes,
    pub manner: &'a Manner,
    /// Where the browser's pointer was left, viewport CSS pixels.
    pub pointer: &'a Mutex<(f64, f64)>,
}

impl Acts<'_> {
    /// The front tab: its DevTools port, target and address.
    fn tab(&self) -> Result<(u16, String, String), String> {
        let about = self.eyes.describe().ok_or("No test browser is open: browser_go with an address opens one.")?;
        let (shared, _) = self.eyes.journal().ok_or("No test browser is open.")?;
        let j = shared.journal();
        let page = j.active().ok_or("The browser has no tab.")?;
        Ok((about.port, page.target.clone(), page.url.clone()))
    }

    fn driver(&self) -> Result<(Driver, String), String> {
        let (port, target, url) = self.tab()?;
        Ok((Driver::open(port, &target)?, url))
    }

    pub fn go(&self, args: &Value) -> Result<String, String> {
        let url = args["url"].as_str().filter(|u| !u.trim().is_empty()).ok_or("url must be text: the address")?;
        let kind = Profile::parse(&args["profile"])?;
        let opened = match self.eyes.describe() {
            None => {
                let o = self.eyes.open(args["browser"].as_str().unwrap_or("chrome"), url, kind)?;
                match &o.signed_in {
                    Some(t) => format!("{} opened {}. ", o.name, super::signed_in_words(t)),
                    None => format!("{} opened (a test browser with a throwaway profile; browser_close ends it). ", o.name),
                }
            }
            // The open one is the wrong kind: going on in it would show the
            // user's accounts where none were asked for, or none where they were.
            Some(a) if args["profile"].is_string() && a.user != (kind == Profile::User) => {
                let has = if a.user { "a copy of the user's sign-ins" } else { "a throwaway profile without the user's sign-ins" };
                let want = if a.user { "test" } else { "user" };
                return Err(format!("The open test browser has {has}: browser_close it first, then browser_go with profile {want}."));
            }
            Some(_) => String::new(),
        };
        if !opened.is_empty() && !url.trim().starts_with("about:") {
            self.left_blank();
        }
        let (mut d, _) = self.driver()?;
        if opened.is_empty() {
            d.navigate(&super::launch::address(url)?)?;
        }
        let settled = d.settle();
        Ok(format!("{opened}Went to {url}: {settled}.\n{}", d.read(AFTER.0, AFTER.1)?))
    }

    /// Wait for a browser just opened to take its first tab to the address:
    /// until then the tab shows `about:blank`, whose still DOM counted as a
    /// settled page, and the first `browser_go` answered with an empty
    /// `about:blank` (seen 16.11). Bounded by [`OPEN_NAV`]; past it the page
    /// is read as it is, and the answer tells its address.
    fn left_blank(&self) {
        if let Some((shared, _)) = self.eyes.journal() {
            shared.wait(OPEN_NAV, |j| j.active().is_some_and(|p| !p.url.is_empty() && p.url != "about:blank"));
        }
    }

    pub fn read(&self, args: &Value) -> Result<String, String> {
        let items = args["items"].as_u64().map_or(READ.0, |n| n.clamp(5, 500) as usize);
        let chars = args["text"].as_u64().map_or(READ.1, |n| n.clamp(0, 50_000) as usize);
        self.driver()?.0.read(items, chars)
    }

    pub fn click(&self, args: &Value) -> Result<String, String> {
        let query = query(args, false)?;
        let (mut d, url) = self.driver()?;
        let person = as_person(args["pace"].as_str(), self.manner, &url)?;
        let aim = d.aim(&query)?;
        self.press(&mut d, &aim, person)?;
        let settled = d.settle();
        Ok(format!("Clicked {} ({}); {settled}.\n{}", aim.line, how(person), d.read(AFTER.0, AFTER.1)?))
    }

    pub fn fill(&self, args: &Value) -> Result<String, String> {
        let value = args["value"].as_str().ok_or("value must be text: what to put in the field")?;
        let query = query(args, true)?;
        let (mut d, url) = self.driver()?;
        let person = as_person(args["pace"].as_str(), self.manner, &url)?;
        let aim = d.aim(&query)?;
        let mut done = match d.choose(&aim.reference, value)? {
            Some(chosen) => format!("Chose «{chosen}» in {}", aim.line),
            None => {
                if person {
                    self.press(&mut d, &aim, true)?;
                }
                d.focus(&aim.reference)?;
                d.type_text(value, person.then(Dice::now).as_mut())?;
                format!("Filled {} with «{value}»", aim.line)
            }
        };
        if args["submit"] == true {
            d.enter()?;
            done.push_str(", pressed Enter");
        }
        let settled = d.settle();
        Ok(format!("{done} ({}); {settled}.\n{}", how(person), d.read(AFTER.0, AFTER.1)?))
    }

    /// Click the element aimed at; a person's way there from where the
    /// pointer was left.
    fn press(&self, d: &mut Driver, aim: &Aim, person: bool) -> Result<(), String> {
        let from = *self.pointer.lock().unwrap_or_else(|e| e.into_inner());
        let at = d.click(from, (aim.x, aim.y), person.then(Dice::now).as_mut())?;
        *self.pointer.lock().unwrap_or_else(|e| e.into_inner()) = at;
        Ok(())
    }
}

fn how(person: bool) -> &'static str {
    if person {
        "as a person"
    } else {
        "at once"
    }
}

/// Which element a call names: `ref` (@12), `selector` or `text` (with
/// `field`: words of a field's label, placeholder or name).
fn query(args: &Value, field: bool) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    if let Some(r) = text("ref") {
        return Ok(json!({ "ref": r }));
    }
    if let Some(s) = text("selector") {
        return Ok(json!({ "selector": s, "first": true }));
    }
    match text("text") {
        Some(t) => Ok(json!({ "text": t, "field": field })),
        None => Err("name the element: ref (its @number from browser_read), text (its words) or selector (CSS)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_developers_own_pages_are_local() {
        for u in ["http://localhost:3000/", "127.0.0.1:8080", "http://[::1]:5173/x", "https://app.test/", "http://shop.localhost", "file:///home/u/a.html", "about:blank", "http://user@localhost/"] {
            assert!(local(u), "{u}");
        }
        for u in ["https://example.com", "google.com", "https://localhost.evil.com/", "http://10.0.0.5/", "https://test.example.org"] {
            assert!(!local(u), "{u}");
        }
    }

    #[test]
    fn a_person_on_sites_out_there_unless_work_was_asked() {
        let m = Manner::default();
        assert!(as_person(None, &m, "https://example.com").unwrap(), "a site out there");
        assert!(!as_person(None, &m, "http://localhost:3000").unwrap(), "the developer's own");
        assert!(!as_person(Some("instant"), &m, "https://example.com").unwrap(), "the call decides");
        m.ask(Some(Mode::Work));
        assert!(!as_person(None, &m, "https://example.com").unwrap(), "work was asked for");
        m.ask(Some(Mode::Human));
        assert!(as_person(None, &m, "http://localhost").unwrap());
        assert!(as_person(Some("slow"), &m, "x").is_err());
    }

    #[test]
    fn an_element_is_named_by_ref_selector_or_words() {
        assert_eq!(query(&json!({ "ref": "@12", "text": "x" }), false).unwrap(), json!({ "ref": "@12" }));
        assert_eq!(query(&json!({ "selector": "#q" }), true).unwrap(), json!({ "selector": "#q", "first": true }));
        assert_eq!(query(&json!({ "text": " Email " }), true).unwrap(), json!({ "text": "Email", "field": true }));
        assert!(query(&json!({}), false).unwrap_err().contains("ref"));
    }
}
