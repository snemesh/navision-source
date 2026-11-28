// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What is inside windows, from the accessibility tree (AT-SPI2): the
//! `ui_tree`, `ui_find` and `ui_focused` tools, and `ui_act`, which does
//! something to one element in one call — through the app at work, with
//! the hands in a person's manner — and answers with what changed.
//!
//! - [`act`]: `ui_act` over any source, with what is [`act::Around`] it.
//! - [`diff`]: what an act changed, in lines.
//! - [`element`]: one element and which ones deserve a line.
//! - [`walk`]: the [`walk::AccessibleSource`] trait and a bounded walk.
//! - [`place`]: which app is a window, window coordinates → desktop pixels.
//! - [`device`]: Chromium's elements in device pixels on a scaled monitor.
//! - [`find`]: forgiving text and role matching.
//! - [`look`]: the answers, over any source.
//! - [`atspi`]: the session's accessibility bus as a source.
//! - [`listen`]: asking apps for their trees (NovaOS's own put them on the
//!   bus only while an assistive client listens).
//! - [`chrome`]: the shell's chrome as the app «NovaOS», from shell hits.
//! - [`roles`]: AT-SPI role names by number.

pub mod act;
pub mod atspi;
pub mod chrome;
pub mod device;
pub mod diff;
pub mod element;
pub mod find;
pub mod listen;
pub mod look;
pub mod place;
pub mod roles;
mod session;
pub mod walk;

use super::{input::Input, manner::Mode, text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use act::{Act, Around, Hand, Pick};
use atspi::Atspi;
use listen::{Listen, Session};
use look::Window;
use nova_ipc::{Button, Gesture, Point, Size};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};
use walk::AccessibleSource;

/// The end of every description here.
macro_rules! hint {
    () => {
        "Act on what you find with ui_act (its #id, or the same words): one call, and it tells what changed. NovaOS's \
            own apps (Files, Помощник, Диски, Разметка, Редактор, the password dialog) expose their trees; some apps \
            expose none or a thin one (Chrome and Electron not started with ACCESSIBILITY_ENABLED=1, games): then \
            screenshot and the hands."
    };
}

/// Ids remembered with their window, so `ui_act` needs only the id: a
/// few answers' worth, forgotten all at once past it.
const REMEMBERED: usize = 5000;

/// Sessions whose buses are kept at once: this server's own and a few
/// desks'. A desk's session ends with it; past this the others are let go
/// and connected again when asked.
const SESSIONS: usize = 4;

/// The a11y tools, with the accessibility bus connected on first use and
/// kept (an idle connection costs nothing and wakes nobody), the hold on
/// apps' trees ([`listen`]) taken on first use, and the hands for `ui_act`.
#[derive(Default)]
pub struct A11y {
    /// The accessibility bus of each session a window's app was on
    /// ([`session`]; `None`: this server's own).
    bus: Mutex<HashMap<Option<String>, Atspi>>,
    listen: Mutex<HashMap<Option<String>, Listen<Session>>>,
    hands: Arc<Input>,
    /// Ids the answers showed → their window (`None`: the chrome).
    seen: Mutex<HashMap<String, Option<u64>>>,
}

impl A11y {
    pub fn new(hands: Arc<Input>) -> Self {
        Self { hands, ..Self::default() }
    }

    /// Remember the ids an answer about `window` shows (`#abcd` at a line's start).
    fn remember(&self, window: Option<u64>, answer: &str) {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() > REMEMBERED {
            seen.clear();
        }
        for l in answer.lines() {
            if let Some(id) = l.trim_start().strip_prefix('#').and_then(|r| r.get(..4)).filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric())) {
                seen.insert(id.to_string(), window);
            }
        }
    }

    fn window_of(&self, id: &str) -> Option<Option<u64>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied()
    }
    fn bus(&self, session: &Option<String>) -> Result<Atspi, String> {
        let mut buses = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = buses.get(session) {
            return Ok(b.clone());
        }
        // A desk's session ends with it: its bus is kept no longer than a few others.
        if buses.len() >= SESSIONS {
            buses.retain(|s, _| s.is_none());
        }
        let b = Atspi::connect_on(session.as_deref())?;
        buses.insert(session.clone(), b.clone());
        Ok(b)
    }

    /// Keep apps' trees on `session`, asking for them when `ask`; while
    /// they may still be registering, when to stop waiting for them.
    fn listen(&self, session: &Option<String>, ask: bool) -> Option<Instant> {
        let mut listen = self.listen.lock().unwrap_or_else(|e| e.into_inner());
        if !listen.contains_key(session) && ask {
            if listen.len() >= SESSIONS {
                listen.retain(|s, _| s.is_none());
            }
            if let Ok(s) = Session::connect_on(session.as_deref()) {
                listen.insert(session.clone(), Listen::new(s, listen::HOLD));
            }
        }
        listen.get(session).and_then(|l| l.ensure(ask))
    }

    /// Run `answer` against the bus for window `w`; a bus that went away is
    /// dropped, so the next call connects again.
    fn with_bus(&self, w: &Window, answer: impl FnOnce(&Atspi) -> Result<String, String>) -> Result<String, String> {
        // A window of «Стол агента» is on the desk's own session ([`session`], #1574).
        let session = w.pid.and_then(session::foreign);
        let bus = self.bus(&session)?;
        // GTK, Qt and browsers put their trees there by themselves; NovaOS's
        // apps wait to be asked.
        let ask = w.pid.is_some_and(|pid| !has_tree(&bus, pid));
        if let Some(until) = self.listen(&session, ask) {
            settle(&bus, w.pid, until);
        }
        let out = answer(&bus);
        if out.is_err() && !bus.alive() {
            self.bus.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        }
        out
    }
}

impl ToolSet for A11y {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("ui_tree", concat!(
                "What is inside a window, from its accessibility tree (AT-SPI): a line per element, indented by level — #id, role, \"name\", (description), [states: focused, checked, selected, expanded, disabled…], = \"value\" of fields and sliders, and bounds x,y w×h in logical desktop pixels, the same as click takes. Nameless containers are folded away; the walk stops at depth, max_nodes and 2 s and says so. Without window_id: the shell's own chrome «NovaOS» — top bar, dock, control centre, Settings, menus, window controls — with the shell's action in brackets.",
                hint!()
            ))
            .optional("window_id", "integer", "The window, as windows lists it; leave out for the shell's chrome")
            .optional("depth", "integer", "Levels below the window to show, 6 by default (1–30)")
            .optional("max_nodes", "integer", "Elements to show at most, 300 by default (10–2000)")
            .read_only()
            .json(),
            Tool::new("ui_find", concat!(
                "Find elements of a window by text (forgiving, case-insensitive, over name, description and value) and/or role (\"button\" also finds toggle buttons): best matches first, each with bounds in logical desktop pixels and the centre to click. Without window_id: places of the shell's chrome «NovaOS» (a dock icon, a Settings section, a control centre switch).",
                hint!()
            ))
            .optional("window_id", "integer", "The window, as windows lists it; leave out for the shell's chrome")
            .optional("text", "string", "Words the element says or holds")
            .optional("role", "string", "Role, or part of it: button, entry, check box, link, menu item, page tab…")
            .read_only()
            .json(),
            Tool::new("ui_focused", concat!(
                "The element with keyboard focus in the focused window, from its accessibility tree: role, name, states, value, bounds in logical desktop pixels and the centre — where type_text and press_keys will go.",
                hint!()
            ))
            .read_only()
            .json(),
            Tool::new("ui_act", UI_ACT)
                .optional("id", "string", "The element's id from ui_tree, ui_find or ui_focused (with or without #)")
                .optional("text", "string", "Instead of id: words the element says, as ui_find takes them")
                .optional("role", "string", "With text: its role, as ui_find takes it (button, entry, check box, link…)")
                .optional("window_id", "integer", WINDOW_OF_ACT)
                .optional("action", "string", "press (default), focus, set_text or set_value")
                .optional("value", "string", "For set_text: the new text (replaces what is there; \"\" empties it); for set_value: a number")
                .json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "ui_tree" => ui_tree(args).and_then(|(w, depth, max)| match w {
                Some(w) => self.with_bus(&w, |bus| look::tree(bus, &w, depth, max)),
                None => shell_hits().map(|h| chrome::tree(&h, max)),
            }),
            "ui_find" => ui_find(args).and_then(|(w, q)| match w {
                Some(w) => self.with_bus(&w, |bus| look::find(bus, &w, &q)),
                None => shell_hits().map(|h| chrome::find(&h, &q)),
            }),
            "ui_focused" => focused_window().and_then(|w| self.with_bus(&w, |bus| look::focused(bus, &w))),
            "ui_act" => self.act(args),
            _ => return None,
        };
        if let (Ok(t), "ui_tree" | "ui_find" | "ui_focused") = (&answer, name) {
            let window = match name {
                "ui_focused" => focused_window().ok().map(|w| w.id),
                _ => args["window_id"].as_u64(),
            };
            self.remember(window, t);
        }
        Some(answer.map(|t| vec![text(t)]))
    }
}

const WINDOW_OF_ACT: &str = "The window, 0 for the chrome; left out: the one the id was seen in, \
    else (with text) the focused window, then the chrome";

const UI_ACT: &str = "Do something to one element of a window or of the shell's chrome, in one call: press it (a button, \
switch, check box, menu item, link, tab, list item), focus it, set_text of a field or set_value of a slider. Name it by its \
#id from ui_tree/ui_find/ui_focused, or by text (and role) as ui_find takes them — the best match is used, and when several \
fit equally you get them to choose by id. At work the app does it itself (AT-SPI), and the hands click its centre at once \
when it cannot; in a person's manner (work_mode human: a test session, a recording) the hands do it at the human pace. \
Waits for the screen to settle and answers with what changed: elements changed, new and gone, windows opened, closed or \
focused — no screenshot needed to see the result.";

impl A11y {
    fn act(&self, args: &Value) -> Result<String, String> {
        let act = match args["action"].as_str().unwrap_or("press") {
            "press" | "click" | "toggle" => Act::Press,
            "focus" => Act::Focus,
            "set_text" | "fill" => Act::SetText(args["value"].as_str().map(str::to_string).ok_or("set_text needs value: the text")?),
            "set_value" => Act::SetValue(match &args["value"] {
                Value::String(v) => v.trim().replace(',', ".").parse().map_err(|_| format!("set_value needs a number, not {v}"))?,
                v => v.as_f64().ok_or("set_value needs value: a number")?,
            }),
            other => return Err(format!("action is press, focus, set_text or set_value, not {other}")),
        };
        let id = args["id"].as_str().map(|i| i.trim().trim_start_matches('#').to_string()).filter(|i| !i.is_empty());
        let pick = match &id {
            Some(id) => Pick::Id(id.clone()),
            None => {
                let query = find::Query::new(args["text"].as_str(), args["role"].as_str());
                Pick::Query(query.map_err(|_| "give id, or text (and role) of the element".to_string())?)
            }
        };
        // The window: asked, else where the id was seen, else the focused one for words; else the chrome.
        let (chosen, guessed) = match &args["window_id"] {
            Value::Null => match id.as_deref().and_then(|i| self.window_of(i)) {
                Some(w) => (w, false),
                None if id.is_none() => (focused_window().ok().map(|w| w.id), true),
                None => (None, false),
            },
            // 0 is no window: the chrome.
            _ => (Some(Args(args).int("window_id")?).filter(|&w| w != 0), false),
        };
        let around = Desk { hands: &self.hands, args };
        let in_window = chosen.map(|id| {
            let w = window(id)?;
            let out = self.with_bus(&w, |bus| act::in_window(bus, &w, &pick, &act, &around))?;
            self.remember(Some(w.id), &out);
            Ok::<_, String>(out)
        });
        match in_window {
            // Words not found in the focused window: maybe the chrome has them.
            Some(Err(e)) if guessed && !e.contains("fit equally") => {
                self.in_chrome(&pick, &act, &around).map_err(|c| format!("{e}\nNot in the chrome either: {c}"))
            }
            Some(done) => done,
            None => self.in_chrome(&pick, &act, &around),
        }
    }

    fn in_chrome(&self, pick: &Pick, act: &Act, around: &Desk) -> Result<String, String> {
        let kept = chrome::elements(&shell_hits()?);
        let out = act::in_chrome(&kept, pick, act, around, || shell_hits().map(|h| chrome::elements(&h)).unwrap_or_default())?;
        self.remember(None, &out);
        Ok(out)
    }
}

/// How long the screen must stay still after an act before its tree is
/// read again: a few frames, enough for a toggle's or a dialog's first
/// frame; an app that answers later is still seen by the next ui_tree.
const SETTLE_QUIET_MS: u64 = 150;
/// How long an act waits for the screen at most: a dialog or a page that
/// takes longer is not waited for — the answer says the screen was still
/// changing, and the agent looks again when it needs to.
const SETTLE_LIMIT_MS: u64 = 3000;

/// The desktop around `ui_act`: NovaOS's windows, the hands at the
/// manner's pace (heard by a test session and a recording), the screen.
struct Desk<'a> {
    hands: &'a Input,
    args: &'a Value,
}

impl Around for Desk<'_> {
    fn windows(&self) -> Vec<diff::Win> {
        connect().and_then(|mut c| c.windows().map_err(nova)).map(|ws| ws.into_iter().map(|w| (w.id, w.title, w.focused)).collect()).unwrap_or_default()
    }

    fn hand(&self, hand: Hand) -> Result<(), String> {
        let gesture = match hand {
            Hand::Click(x, y) => Gesture::Click { at: Point::new(x, y), target: Size::POINT, button: Button::Left, count: 1 },
            Hand::Keys(combo) => Gesture::Keys { combo },
            Hand::Type(text) => Gesture::Type { text },
        };
        let pace = self.hands.manner().mode().pace();
        let o = self.hands.perform("ui_act", gesture, pace, None, None, self.args)?;
        match o.interrupted {
            Some(why) => Err(format!("Stopped: {why}. Wait for the user before acting again.")),
            None => Ok(()),
        }
    }

    fn settle(&self) -> String {
        match connect().and_then(|mut c| c.wait_settled_why(SETTLE_QUIET_MS, SETTLE_LIMIT_MS).map_err(nova)) {
            Ok((true, waited, _)) => format!("The screen settled in {waited} ms."),
            Ok((false, waited, _)) => format!("The screen was still changing after {waited} ms: more may come (ui_tree later)."),
            Err(e) => format!("Could not wait for the screen: {e}."),
        }
    }

    fn human(&self) -> bool {
        self.hands.manner().mode() == Mode::Human
    }
}

fn ui_tree(args: &Value) -> Result<(Option<Window>, usize, usize), String> {
    let depth = optional(args, "depth", 6, 1, 30)?;
    let max = optional(args, "max_nodes", 300, 10, 2000)?;
    Ok((window_arg(args)?, depth, max))
}

fn ui_find(args: &Value) -> Result<(Option<Window>, find::Query), String> {
    let query = find::Query::new(args["text"].as_str(), args["role"].as_str())?;
    Ok((window_arg(args)?, query))
}

/// The window asked about; none: the shell's chrome.
fn window_arg(args: &Value) -> Result<Option<Window>, String> {
    match &args["window_id"] {
        Value::Null => Ok(None),
        _ => window(Args(args).int("window_id")?).map(Some),
    }
}

fn shell_hits() -> Result<Vec<nova_ipc::ShellHit>, String> {
    connect()?.shell_hits().map_err(nova)
}

/// Whether a window on desktop `target` may be matched to an app by name
/// ([`look::Window::by_name`]): on the user's own desktop, or when its app
/// is read on a session of its own (`own_session`, a nested desk's, #1574);
/// a nested desk's window read on the user's bus (no session known: an X11
/// window, a process of another account) would match the user's same-named
/// app and act on the user's desktop (#1170).
fn by_name_on(target: &crate::host::Target, own_session: bool) -> bool {
    matches!(target, crate::host::Target::User | crate::host::Target::Automatic) || own_session
}

/// Whether process `pid` has a tree with something in it on the bus.
fn has_tree(bus: &Atspi, pid: u32) -> bool {
    bus.apps().ok().is_some_and(|apps| apps.iter().filter(|a| a.pid == Some(pid)).any(|a| bus.element(&a.root).is_ok_and(|e| !e.children.is_empty())))
}

/// How long the first tree on the bus is given to fill in: it follows the
/// window's first frame after it registered, a few frames at most.
const TREE_FILLS: std::time::Duration = std::time::Duration::from_millis(150);

/// How often [`settle`] looks at the bus, only while a tool call waits for
/// an app's tree: AT-SPI says nothing when a tree first appears.
const TREE_LOOK: std::time::Duration = std::time::Duration::from_millis(50);

/// Apps were just asked for their trees: wait, until `until` at most, for
/// the window's process to put something on the bus.
fn settle(bus: &Atspi, pid: Option<u32>, until: Instant) {
    let Some(pid) = pid else { return };
    while Instant::now() < until {
        if has_tree(bus, pid) {
            std::thread::sleep(TREE_FILLS);
            return;
        }
        std::thread::sleep(TREE_LOOK);
    }
}

/// A whole-number argument, `default` when missing, kept within `min..=max`.
fn optional(args: &Value, key: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
    match &args[key] {
        Value::Null => Ok(default),
        v => v.as_u64().map(|n| (n as usize).clamp(min, max)).ok_or_else(|| format!("{key} must be a whole number")),
    }
}

fn window(id: u64) -> Result<Window, String> {
    pick(|w| w.id == id).ok_or_else(|| format!("no window {id}: windows lists them"))?
}

fn focused_window() -> Result<Window, String> {
    pick(|w| w.focused).ok_or_else(|| "no window has keyboard focus".to_string())?
}

/// The window that `which`, with the scale of the monitor it is on.
fn pick(which: impl Fn(&nova_ipc::WindowInfo) -> bool) -> Option<Result<Window, String>> {
    let mut nova_os = match connect() {
        Ok(c) => c,
        Err(e) => return Some(Err(e)),
    };
    let windows = match nova_os.windows() {
        Ok(w) => w,
        Err(e) => return Some(Err(nova(e))),
    };
    let info = windows.iter().find(|w| which(w))?;
    let mut w = Window::from(info);
    w.by_name = by_name_on(&crate::host::target(), w.pid.and_then(session::foreign).is_some());
    // An older compositor or a window between monitors: as if at ×1.
    if let Some(o) = nova_os.outputs().ok().and_then(|outs| outs.into_iter().find(|o| o.name == info.output)) {
        w.scale = o.scale;
    }
    Some(Ok(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_nested_desks_window_is_not_matched_by_name_on_the_users_bus() {
        use crate::host::Target;
        let stand = Target::Stand { name: "fix".into(), socket: "/r/comp.sock".into() };
        assert!(!by_name_on(&stand, false), "#1170: a same-named app on the user's bus is the user's");
        assert!(!by_name_on(&Target::Agent("/r/comp.sock".into()), false));
        assert!(by_name_on(&stand, true), "the stand's own session has only the stand's apps");
        assert!(by_name_on(&Target::User, false) && by_name_on(&Target::Automatic, false));
    }

    #[test]
    fn every_look_points_at_ui_act() {
        for t in A11y::default().tools().iter().filter(|t| t["name"] != "ui_act") {
            let d = t["description"].as_str().unwrap();
            assert!(d.ends_with(hint!()), "{d}");
            assert_eq!(t["annotations"]["readOnlyHint"], true);
        }
    }

    #[test]
    fn ids_an_answer_shows_are_remembered_with_their_window() {
        let a = A11y::default();
        a.remember(Some(7), "Window 7 «Notes»…\n#ab12 frame \"Notes\"\n  #cd34 push button \"Save\" · 1,1 2×2\nTruncated: …");
        a.remember(None, "  #zz99 button \"Wi-Fi\"");
        assert_eq!(a.window_of("cd34"), Some(Some(7)));
        assert_eq!(a.window_of("zz99"), Some(None), "the chrome");
        assert_eq!(a.window_of("Trun"), None);
    }

    #[test]
    fn ui_act_checks_its_arguments_before_acting() {
        let a = A11y::default();
        let err = |args: Value| a.act(&args).unwrap_err();
        assert!(err(json!({ "action": "lick", "id": "ab12" })).contains("press, focus"));
        assert!(err(json!({ "action": "set_text", "id": "ab12" })).contains("needs value"));
        assert!(err(json!({ "action": "set_value", "id": "ab12", "value": "loud" })).contains("number"));
        assert!(err(json!({})).contains("give id, or text"));
    }

    #[test]
    fn arguments_are_checked_before_anything_is_asked() {
        assert_eq!(optional(&json!({}), "depth", 6, 1, 30), Ok(6));
        assert_eq!(optional(&json!({ "depth": 99 }), "depth", 6, 1, 30), Ok(30));
        assert_eq!(optional(&json!({ "depth": 0 }), "depth", 6, 1, 30), Ok(1));
        assert!(optional(&json!({ "depth": "deep" }), "depth", 6, 1, 30).is_err());
        assert!(ui_tree(&json!({ "window_id": "x" })).is_err());
        assert!(ui_find(&json!({ "window_id": 1 })).unwrap_err().contains("text, role or both"));
        assert!(matches!(window_arg(&json!({})), Ok(None)), "no window: the chrome");
    }
}
