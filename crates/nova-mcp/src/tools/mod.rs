// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tool registry: every set of tools `nova-mcp` serves, behind one
//! trait, and the list of those sets.
//!
//! A new ability is a new [`ToolSet`] in its own module plus one line in
//! [`Registry::nova`] — never another branch in a shared `match`.
//!
//! - [`a11y`]: what is inside windows, from their accessibility trees,
//!   and acting on an element by its id (`ui_act`) with what changed.
//! - [`aim`]: where the hands land — a point of a screenshot the agent
//!   saw (`shot:`) or words on the screen, made a desktop point.
//! - [`agent_desk`]: «Стол агента» — the agent's own NovaOS in a window,
//!   and which desktop every other tool acts on.
//! - [`apps`]: installed apps — list them with their packages, start,
//!   hide or show one in «Программы», remove one.
//! - [`board`]: a project's board for its sessions — read it, look at a
//!   neighbour task, write a note for the others (served by `nova-subtasks`).
//! - [`catalog`]: the tools as a catalog for a CLI that would carry every
//!   schema in every request — the everyday ones whole, the rest by a line.
//! - [`desktop`]: windows, desktops, programs, folders in Files.
//! - [`dispatch`]: the dispatcher's tools — background tasks in nova-agentd
//!   (a server of its own, `nova-dispatch`: [`Registry::dispatch`]).
//! - [`subtasks`]: a task's tools to start subtasks under itself (a server
//!   of its own, `nova-subtasks`: [`Registry::subtasks`]).
//! - [`how`]: `how_to` — the ready call for a task in words, from a map
//!   of tasks, the tools, Settings' switches, shortcuts, apps and the chrome.
//! - [`input`]: the agent's hands — pointer, clicks, drags, the wheel,
//!   typing and key combos, at once or as a person does them; waiting for
//!   the screen.
//! - [`manner`]: how the agent acts now — at work (straight through
//!   NovaOS, input at once) or as a person (tests, recordings, when asked).
//! - [`layout`]: where windows and monitors are (`windows`, `outputs`).
//! - [`media`]: music players — play, pause, skip, seek, volume, the top
//!   bar's music capsule.
//! - [`record`]: screen recordings — the whole to watch and a few
//!   pictures with a timeline for a model (hears the hands too).
//! - [`reading`]: text on the screen or a screenshot, by OCR, with each
//!   word's box on the desktop (`read_text`).
//! - [`vet`]: a skill or plugin folder checked for harm before an agent
//!   installs it (`vet_package`), as «Настроить» checks what it installs.
//! - [`reclaim`]: «Освободить место» — what sessions and tasks left on
//!   the disk, listed with sizes, the chosen part removed (nova-agentd).
//! - [`restart`]: restart the user's NovaOS, at once or once no agent works.
//! - [`schedule`]: a repeat's schedule as the model says it, shared by
//!   `repeat_task` and a chat's own `repeat_me`.
//! - [`settings`]: the user's settings agents may change — the look, the
//!   system as the control centre sets it — and Settings' sections as data.
//! - [`shortcuts`]: Settings → Сочетания — list them; a change waits for
//!   the user's yes in a NovaOS window.
//! - [`stand`]: «Стенд» — a build under test in a window of the user's,
//!   opened by `desk_open` with `build` (the session checks its change).
//! - [`shots`]: the screenshotter — see the screen, ask the user to point
//!   at something, mark a screenshot up, open it in «Разметка», copy it.
//! - [`system`]: the user's projects and the state of this machine.
//! - [`taste`]: `note_taste` — the user's taste notebook, what they like
//!   and dislike in the agents' work (after their reactions in the chat).
//! - [`tray`]: programs in the tray, clicks and menus of their icons.
//! - [`voice`]: the voice of NovaOS — say something aloud to the user,
//!   list the voices.
//! - [`mod@test`]: test sessions — test an app as a real user, get a UX report
//!   (hears the hands through [`input::Watcher`]).
//! - [`web`]: a test browser — what its DevTools see (console, network;
//!   a test session's witness) and acting in its page through them.

pub mod a11y;
pub mod agent_desk;
pub mod aim;
pub mod apps;
pub mod board;
pub mod catalog;
pub mod desk_lease;
pub mod desktop;
pub mod dispatch;
pub mod how;
pub mod input;
pub mod keyboard;
pub mod layout;
pub mod manner;
pub mod media;
pub mod mic;
mod project_summary;
mod turn_input;
pub mod reading;
pub mod vet;
pub mod reclaim;
pub mod record;
pub mod restart;
mod routing;
pub mod schedule;
pub mod settings;
pub mod shortcuts;
pub mod shots;
pub mod stand;
pub mod subtasks;
pub mod system;
pub mod taste;
pub mod test;
pub mod tray;
pub mod voice;
pub mod web;

use serde_json::{json, Map, Value};
use std::{borrow::Cow, sync::Arc};

/// A set of MCP tools: what they are and how to call them.
pub trait ToolSet {
    /// MCP tool descriptions (`name`, `description`, `inputSchema`, …).
    fn tools(&self) -> Vec<Value>;
    /// MCP content blocks of a call, or the error text; `None`: `name` is
    /// not one of this set's tools. Runs on its own thread and may block.
    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>>;
    /// Whether the tool `name` switches the desktop the tools act on: it
    /// waits for the calls under way and holds back new ones until it is
    /// done ([`crate::host::Switch`]).
    fn switches_desk(&self, _name: &str) -> bool {
        false
    }
    /// What a switch waits for before it holds the other calls back:
    /// `Some(Err)` ends the call. The user's answer to `desk_use("user")`
    /// comes when it comes, and no other call of the agent waits for it
    /// meanwhile, nor stays held when the agent gives the call up.
    fn before_switch(&self, _name: &str, _args: &Value) -> Option<Result<(), String>> {
        None
    }
}

/// A tool set that can serve calls from many threads at once.
pub type Set = Box<dyn ToolSet + Send + Sync>;

/// A set shared with other sets (the hands, which `ui_act` and the browser
/// also use) serves its own tools too.
impl<T: ToolSet + ?Sized> ToolSet for Arc<T> {
    fn tools(&self) -> Vec<Value> {
        (**self).tools()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        (**self).call(name, args)
    }

    fn switches_desk(&self, name: &str) -> bool {
        (**self).switches_desk(name)
    }

    fn before_switch(&self, name: &str, args: &Value) -> Option<Result<(), String>> {
        (**self).before_switch(name, args)
    }
}

/// Who a server is to the agent: MCP's `serverInfo` and `instructions`.
#[derive(Debug, Clone, Copy)]
pub struct About {
    pub name: &'static str,
    pub title: &'static str,
    pub instructions: &'static str,
}

/// `nova-mcp`.
pub const NOVA: About = About { name: "nova", title: "NovaOS", instructions: crate::rpc::INSTRUCTIONS };

/// Every tool set, answering `tools/list` and `tools/call`.
pub struct Registry {
    sets: Vec<Set>,
    about: About,
    /// Served as a [`catalog`]: the instructions it was given, now in it.
    catalog: Option<&'static str>,
}

impl Registry {
    pub fn new(sets: Vec<Set>) -> Self {
        Self { sets, about: NOVA, catalog: None }
    }

    /// Served as a [`catalog`] when `on`.
    pub fn catalog(mut self, on: bool) -> Self {
        if on && self.catalog.is_none() {
            self.catalog = Some(std::mem::replace(&mut self.about.instructions, catalog::INSTRUCTIONS));
        }
        self
    }

    /// The same sets, presented as `about`.
    pub fn about(mut self, about: About) -> Self {
        self.about = about;
        self
    }

    pub fn identity(&self) -> &About {
        &self.about
    }

    /// The dispatcher's tools (`nova-dispatch`).
    pub fn dispatch() -> Self {
        Self::new(vec![Box::new(dispatch::Dispatch::from_env()), Box::new(mic::Mic)]).about(dispatch::ABOUT)
    }

    /// The dispatcher's `nova` (`nova-system`): the machine's summaries and
    /// the user's desktop — eyes, windows, programs, hands — and nothing
    /// else of [`Self::nova`] ([`nova_agent::desk`]). Its binary points the
    /// calls at the user's desktop, never a testing one.
    pub fn system() -> Self {
        let sets = Self::nova().sets;
        Self::new(vec![Box::new(Only { sets, names: nova_agent::desk::tools().collect() })]).about(About {
            name: nova_agent::desk::SERVER,
            title: "NovaOS desktop",
            instructions: "The machine's summaries and the user's own desktop, as the user sees it: screenshot and read_text to look, \
                           windows to list and focus_window, move_window, close_window to manage them, launch_app, run, open_folder \
                           and browser_open to open programs, folders and pages, ui_find, ui_tree and ui_act to press an element of a \
                           window by its words, and the hands (click, type_text, press_keys, scroll, wait_settled) where nothing else \
                           reaches. For a look or a short action; long work of many steps goes to a background task.",
        })
    }

    /// A task's tools to start subtasks (`nova-subtasks`).
    pub fn subtasks() -> Self {
        let mut sets: Vec<Set> = vec![Box::new(subtasks::Subtasks::from_env())];
        match std::env::var_os(nova_agent::wire::COMPANION_VAR) {
            // A chat's voice companion pauses the talk's microphone too; a task has no talk of its own.
            Some(_) => sets.push(Box::new(mic::Mic)),
            // A session of a project reads and writes its board by the same door ([`board`]); the voice has its chat's eyes only.
            None => sets.push(Box::new(board::Board::from_env())),
        }
        Self::new(sets).about(subtasks::ABOUT)
    }

    /// What NovaOS gives agents. Add a set here — one line.
    pub fn nova() -> Self {
        // A test session hears the hands and the test browser's eyes; one
        // recorder and one test browser for this process.
        let eyes = Arc::new(web::Eyes::nova());
        let recorder = Arc::new(test::Recorder::nova().witnessed(eyes.clone()));
        let records = Arc::new(record::Records::new(Box::new(record::Nova)));
        let hands = input::Watchers(vec![recorder.clone(), records.clone()]);
        // Work by default; a test session or a recording needs a person.
        let manner = Arc::new(manner::Manner::from_env().heeding(recorder.clone()).heeding(records.clone()));
        let input = Arc::new(input::Input::watched(Arc::new(hands), manner.clone()));
        Self::new(vec![
            Box::new(manner::Modes(manner)),
            Box::new(how::How::nova()),
            Box::new(layout::Layout),
            Box::new(a11y::A11y::new(input.clone())),
            Box::new(desktop::Desktop),
            Box::new(apps::Apps),
            Box::new(shots::Shots),
            Box::new(reading::Reading),
            Box::new(vet::Vet),
            Box::new(input.clone()),
            Box::new(test::Test::new(recorder.clone())),
            Box::new(record::Record::new(records)),
            Box::new(web::Web::new(eyes, input)),
            Box::new(system::System),
            Box::new(agent_desk::AgentDesk::new(recorder)),
            Box::new(tray::Tray),
            Box::new(media::Media),
            Box::new(settings::Settings),
            Box::new(shortcuts::Shortcuts),
            Box::new(voice::Voice),
            Box::new(restart::Restart),
            Box::new(reclaim::Reclaim::nova()),
            Box::new(taste::Taste::nova()),
        ])
    }

    /// Every tool, as `tools/list` returns them; the everyday ones marked
    /// to be loaded up front ([`UP_FRONT`]).
    pub fn tools(&self) -> Vec<Value> {
        let all = self.sets.iter().flat_map(|s| s.tools()).map(up_front).collect();
        match self.catalog {
            Some(instructions) => catalog::tools(all, instructions),
            None => all,
        }
    }

    /// The `tools/call` result: content, or the error as content with
    /// `isError` (MCP's tool errors, which the model reads).
    pub fn call(&self, name: &str, args: &Value) -> Value {
        if self.catalog.is_some() {
            if name == nova_agent::tool_catalog::INFO {
                let all: Vec<Value> = self.sets.iter().flat_map(|s| s.tools()).collect();
                return content(catalog::info(&all, args));
            }
            if let Some((inner, inner_args)) = nova_agent::tool_catalog::through(name, args) {
                if inner == name || inner == nova_agent::tool_catalog::INFO {
                    return content(Err(format!("call_tool runs a tool of tool_info's list, not {inner}")));
                }
                return self.call(&inner, &inner_args);
            }
        }
        if let Some(Err(error)) = self.sets.iter().find_map(|s| s.before_switch(name, args)) {
            return json!({ "content": [text(error)], "isError": true });
        }
        // One desktop for the whole call, taken once it may begin.
        let _call = crate::host::begin_routed(self.sets.iter().any(|s| s.switches_desk(name)), routing::testing(name));
        content(self.sets.iter().find_map(|s| s.call(name, args)).unwrap_or_else(|| Err(format!("unknown tool {name}"))))
    }

    /// One line per tool — `name(arg, optional?) — first sentence` — for
    /// humans (`nova-mcp --describe`) and agents' instructions.
    pub fn describe(&self) -> String {
        self.tools().iter().map(summary).collect::<Vec<_>>().join("\n")
    }
}

/// A call's result as MCP gives it: content, or the error as content
/// with `isError`.
fn content(result: Result<Vec<Value>, String>) -> Value {
    match result {
        Ok(content) => json!({ "content": content }),
        Err(error) => json!({ "content": [text(error)], "isError": true }),
    }
}

/// Sets that serve only the tools `names` of theirs: a narrow server made
/// of the full one's sets ([`Registry::system`]), the same code behind
/// each tool.
struct Only {
    sets: Vec<Set>,
    names: Vec<&'static str>,
}

impl Only {
    fn has(&self, name: &str) -> bool {
        self.names.contains(&name)
    }
}

impl ToolSet for Only {
    fn tools(&self) -> Vec<Value> {
        self.sets.iter().flat_map(|s| s.tools()).filter(|t| t["name"].as_str().is_some_and(|n| self.has(n))).collect()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        self.has(name).then(|| self.sets.iter().find_map(|s| s.call(name, args)))?
    }

    fn switches_desk(&self, name: &str) -> bool {
        self.has(name) && self.sets.iter().any(|s| s.switches_desk(name))
    }

    fn before_switch(&self, name: &str, args: &Value) -> Option<Result<(), String>> {
        self.has(name).then(|| self.sets.iter().find_map(|s| s.before_switch(name, args)))?
    }
}

/// The tools most tasks begin with. Claude Code defers MCP tools behind its
/// tool search: a task's first turn then only loads the tool it means to
/// call — a whole turn of the model (2–3 s) on every task (the desk eval,
/// `docs/EVALS.md`). These are marked to be loaded up front
/// (`_meta["anthropic/alwaysLoad"]`); the rest stay found by search, so
/// the prompt does not carry every schema of every set.
pub const UP_FRONT: [&str; 22] = [
    "how_to", "work_mode", "windows", "focus_window", "close_window", "maximize_window", "launch_app", "run", "open_folder", "ui_find", "ui_tree", "ui_act",
    "set_system", "set_look", "change_setting", "settings", "open_settings", "screenshot", "browser_go", "browser_read", "browser_click", "browser_fill",
];

/// MCP's key that asks Claude Code to load a tool up front.
const ALWAYS_LOAD: &str = "anthropic/alwaysLoad";

fn up_front(mut tool: Value) -> Value {
    if tool["name"].as_str().is_some_and(|n| n == project_summary::NAME || UP_FRONT.contains(&n)) {
        tool["_meta"] = json!({ ALWAYS_LOAD: true });
    }
    tool
}

fn summary(tool: &Value) -> String {
    let schema = &tool["inputSchema"];
    let required: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    // Required arguments in the order the tool gives them, then the rest.
    let optional = schema["properties"].as_object().into_iter().flatten().map(|(name, _)| name.as_str()).filter(|name| !required.contains(name)).map(|name| format!("{name}?"));
    let args: Vec<String> = required.iter().map(|name| name.to_string()).chain(optional).collect();
    let description = tool["description"].as_str().unwrap_or("");
    let first = description.split_inclusive(". ").next().unwrap_or(description).trim_end();
    format!("{}({}) — {first}", tool["name"].as_str().unwrap_or("?"), args.join(", "))
}

/// A text content block.
pub fn text(t: impl Into<String>) -> Value {
    json!({ "type": "text", "text": t.into() })
}

/// A simple tool's description, built up: arguments are plain JSON types.
pub struct Tool {
    name: &'static str,
    description: Cow<'static, str>,
    properties: Map<String, Value>,
    required: Vec<&'static str>,
    read_only: bool,
}

impl Tool {
    /// A description is fixed text, or words built for the language spoken.
    pub fn new(name: &'static str, description: impl Into<Cow<'static, str>>) -> Self {
        Self { name, description: description.into(), properties: Map::new(), required: Vec::new(), read_only: false }
    }

    /// An argument the call must have.
    pub fn arg(mut self, name: &'static str, kind: &str, description: &str) -> Self {
        self.required.push(name);
        self.optional(name, kind, description)
    }

    pub fn optional(mut self, name: &'static str, kind: &str, description: &str) -> Self {
        self.properties.insert(name.into(), json!({ "type": kind, "description": description }));
        self
    }

    /// An argument that is a list of strings, which may be left out.
    pub fn optional_strings(mut self, name: &'static str, description: &str) -> Self {
        self.properties.insert(name.into(), json!({ "type": "array", "items": { "type": "string" }, "description": description }));
        self
    }

    /// An argument that is a list of whole numbers, which may be left out.
    pub fn optional_ints(mut self, name: &'static str, description: &str) -> Self {
        self.properties.insert(name.into(), json!({ "type": "array", "items": { "type": "integer" }, "description": description }));
        self
    }

    /// It only looks: MCP's `readOnlyHint`.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub fn json(self) -> Value {
        let mut tool = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": { "type": "object", "properties": self.properties, "required": self.required },
        });
        if self.read_only {
            tool["annotations"] = json!({ "readOnlyHint": true });
        }
        tool
    }
}

/// Arguments of a call, read with errors the model understands.
pub struct Args<'a>(pub &'a Value);

impl Args<'_> {
    pub fn int(&self, key: &str) -> Result<u64, String> {
        self.0[key].as_u64().ok_or_else(|| self.wrong(key, "a whole number"))
    }

    pub fn number(&self, key: &str) -> Result<f64, String> {
        self.0[key].as_f64().ok_or_else(|| self.wrong(key, "a number"))
    }

    pub fn boolean(&self, key: &str) -> Result<bool, String> {
        self.0[key].as_bool().ok_or_else(|| self.wrong(key, "true or false"))
    }

    pub fn text(&self, key: &str) -> Result<String, String> {
        self.0[key].as_str().map(str::to_string).ok_or_else(|| self.wrong(key, "text"))
    }

    /// «{key} must be {what}»; when it was not passed at all, also the
    /// names the model did pass, so that a wrong name (`message` for
    /// `text`, `delaySeconds` for `minutes`) is plain from the error.
    fn wrong(&self, key: &str, what: &str) -> String {
        if !self.0[key].is_null() {
            return format!("{key} must be {what}");
        }
        let names: Vec<&str> = self.0.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
        match names.is_empty() {
            true => format!("{key} is missing: it must be {what}"),
            false => format!("{key} is missing: it must be {what}; given: {}", names.join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-11: the voice's dispatcher had only the summaries (#1032)
    /// and handed «open the browser» to a task; the user talks and does
    /// not touch the keyboard, so it has the desktop's eyes and hands.
    #[test]
    fn the_dispatcher_sees_and_works_the_desktop_and_nothing_more() {
        let registry = Registry::system();
        let tools = registry.tools();
        let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort_unstable();
        let mut wanted: Vec<&str> = nova_agent::desk::tools().collect();
        wanted.sort_unstable();
        assert_eq!(names, wanted, "every tool of the list is served, and only those");
        assert_eq!(registry.identity().name, "nova");
        let status = registry.call("system_status", &json!({}));
        assert_ne!(status["isError"], true, "{status}");
        assert!(status["content"][0]["text"].as_str().unwrap().contains("Memory:"));
        for name in ["remove_app", "set_system", "restart_novaos", "test_start", "record_start", "desk_use", "free_space"] {
            let refused = registry.call(name, &json!({}));
            assert_eq!(refused["isError"], true, "{name}");
            assert!(refused["content"][0]["text"].as_str().unwrap().contains("unknown tool"), "{name}: {refused}");
        }
    }

    #[test]
    fn tool_names_are_unique_across_sets() {
        let tools = Registry::nova().tools();
        let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().expect("every tool has a name")).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a tool name is in two sets");
        for name in ["windows", "outputs", "set_window_frame", "maximize_window", "fullscreen_window", "toggle_tiling", "set_layout", "swap_master", "run", "apps", "launch_app", "hide_app", "remove_app", "screenshot", "system_status", "click", "type_text", "press_keys", "wait_settled", "pointer_position", "test_start", "test_note", "test_finish", "test_status", "browser_open", "browser_close", "web_console", "web_network", "web_page", "ui_tree", "ui_find", "ui_focused", "desk_open", "desk_close", "desk_use", "desk_status", "say", "voices", "record_start", "record_mark", "record_stop", "record_digest", "settings", "open_settings", "system_controls", "set_system", "set_look", "change_setting", "shortcuts", "set_shortcut"] {
            assert!(names.contains(&name), "{name}");
        }
    }

    #[test]
    fn everyday_tools_load_up_front_and_the_rest_by_search() {
        let tools = Registry::nova().tools();
        for name in UP_FRONT {
            let t = tools.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("no tool {name}"));
            assert_eq!(t["_meta"][ALWAYS_LOAD], true, "{name}");
        }
        let deferred = tools.iter().filter(|t| t["_meta"].is_null()).count();
        assert!(deferred > tools.len() / 2, "most stay deferred: {deferred} of {}", tools.len());
    }

    #[test]
    fn every_tool_is_described_for_an_agent() {
        for tool in Registry::nova().tools() {
            assert!(tool["description"].as_str().is_some_and(|d| d.len() > 20), "{tool}");
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        }
    }

    #[test]
    fn unknown_tools_and_bad_arguments_are_tool_errors() {
        let r = Registry::nova();
        assert_eq!(r.call("teleport", &json!({}))["isError"], true);
        assert_eq!(r.call("focus_window", &json!({ "id": "x" }))["isError"], true);
        assert_eq!(r.call("set_window_frame", &json!({ "id": 1, "x": 0, "y": 0, "w": 0, "h": 10 }))["isError"], true);
    }

    #[test]
    fn describe_is_one_line_per_tool() {
        let r = Registry::nova();
        let text = r.describe();
        assert_eq!(text.lines().count(), r.tools().len());
        let line = text.lines().find(|l| l.starts_with("set_window_frame(")).unwrap();
        assert!(line.starts_with("set_window_frame(id, x, y, w, h) — "), "{line}");
        assert!(text.lines().any(|l| l.starts_with("screenshot(") && l.contains("window?")), "{text}");
    }

    #[test]
    fn tool_builder_marks_required_and_read_only() {
        let t = Tool::new("t", "A test tool.").arg("id", "integer", "Id").optional("n", "string", "Name").read_only().json();
        assert_eq!(t["inputSchema"]["required"], json!(["id"]));
        assert_eq!(t["inputSchema"]["properties"]["n"]["type"], "string");
        assert_eq!(t["annotations"]["readOnlyHint"], true);
    }
}
