// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The MCP server loop: JSON-RPC 2.0 lines in, replies out, tool calls in
//! parallel.
//!
//! The reading thread answers `initialize`, `tools/list` and `ping` itself
//! and gives every `tools/call` its own thread, so a call that waits for
//! the user (`pick_screenshot`) or a slow one never holds the others. At
//! most [`MAX_PARALLEL`] calls run at once; one more is run on the reading
//! thread, which stops reading until it is done — backpressure instead of
//! an unbounded pile of threads. Every reply goes through one channel to
//! one writer thread, so lines never interleave. Nothing runs between
//! requests: the reader blocks on stdin, the writer on its channel.
//!
//! A line that is not JSON, not UTF-8 or too long ([`crate::line`]) gets a
//! parse error and the server reads on. `notifications/cancelled` for a
//! call still running drops its reply, as MCP asks; the call itself runs
//! to its end (a thread is not stopped from outside), but one that waits
//! for the user on NovaOS's socket has that wait ended ([`crate::host::Cancel`]).

use crate::line::{self, Line, MAX_LINE};
use crate::tools::Registry;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{channel, Sender},
        Arc, Mutex,
    },
    thread,
};

const PROTOCOL: &str = "2025-06-18";
/// Tool calls running at once, each on its own thread.
pub const MAX_PARALLEL: usize = 16;

pub(crate) const INSTRUCTIONS: &str = "Tools of NovaOS. GUI tools default to your isolated testing desktop on the workspace chosen in System Brain (default 5). The user's own desktop is theirs: desk_use(\"user\") (with why) only when the user asked for it — something done to their own windows, or checked or tested on their own desktop — and NovaOS then asks them in its own window (or a lease from your dispatcher lets it through). Checking or testing goes on the testing desktop by default, a «live» check of the installed NovaOS too: it runs the installed build. Settings and machine commands do not open a testing desktop. How to act: at work (the default) go straight through NovaOS — every button of it is a command — not with eyes and hands: how_to(task) gives the ready call for a task in words; then call it. Inside a window: ui_find or ui_tree, then ui_act on the element by its #id or its words — one call that presses, focuses or fills it and answers with what changed (no screenshot needed). In any app (Telegram, Files, an editor, a game): an app that shows few elements, or none, is aimed at by its words — click with text (read from the screen; nth picks one of several) — or by a screenshot — click with shot: N and that picture's pixels; never work out desktop coordinates from a picture yourself. A service that has tools of its own (tg for Telegram) goes through those rather than its window. Type with window after clicking the field: the keys wait for it to take the keyboard; wait_settled with window or area waits for what you act on, not for clocks elsewhere. In a browser: browser_go (an address; opens the test browser), browser_read, browser_click, browser_fill — one call each, answered with the page. The hands land at once at work. Act as a person — the hands at the human pace, wait_settled and screenshot to look — only when a person's experience is the point: a test session (test_start), a screen recording for a demo (record_start), or when the user asks you to act like a person (work_mode human); sites out there get a person's rhythm in the browser by themselves. work_mode tells or changes the manner. Windows: list them with their frames and the monitors (windows, outputs), focus, close, move to another desktop, place and size them (set_window_frame), maximize, fullscreen, tile a desktop (toggle_tiling) with a layout of its own (set_layout: columns, master, centered, dwindle, spiral, grid, monocle; swap_master); coordinates are logical desktop pixels, the same for windows, outputs and screenshot areas. Settings: read any section of Settings as data (settings), change the look (set_look: theme, accent, wallpaper, glass, dock, top bar) and the system as the control centre does (system_controls, set_system: volume, mute, sound output, brightness, Wi‑Fi and Bluetooth on, night mode, power profile), any other control of Settings by name (change_setting: pointer and scroll speed, natural scrolling, keyboard layout and languages, wallpaper motion, the terminal, sounds, screenshots), open Settings for the user (open_settings). Desktops, apps (apps with their packages, launch_app, hide_app and remove_app for «Программы»), programs started as the dock does (run), folders in Files. The screenshotter: see the screen, a monitor, an area or a window, ask the user to point at something, mark screenshots up, open them in Разметка, copy them. Hands: move the pointer, click, drag, scroll, type and press keys (pointer_move, click, drag, scroll, type_text, press_keys) — for what has no command and no accessible element (games, a canvas); the user sees a halo around the pointer and can take over at any moment. Test an app as a real user and get a UX report: test_start (goal, persona), then for each step of the scenario test_step, act with the hands at the human pace, wait_settled, screenshot to look, test_note what a real user would feel (hesitation, misclick, confusing, bug…); end with test_finish (summary, verdict) — gestures are logged with pictures by themselves, and the screen is recorded as a video the report links step by step. Record the screen to show what you did (record_start, record_mark at a moment worth seeing, record_stop): the folder gets player.html to watch and timeline.md — a few pictures after each gesture, mark and big change, with the gestures between them; read that instead of every frame (record_digest tells it again with another budget or a part of it). GUI tools automatically open your testing desktop («Стол агента») on the workspace configured in System Brain (default 5), with its own pointer and windows; the user stays on their desktop. Tell them they may switch there to watch. desk_use(\"user\") is only for what the user asked to be done or checked on their own desktop, and NovaOS asks them before it happens; desk_close resets the automatic testing destination. Focusing or moving a test container cannot bring it onto the user's desktop. Test reports stay in the tested desktop. To check a change of NovaOS itself before it lands, desk_open with build (a worktree's absolute target/release) opens a «Стенд» of that build instead — fresh each time, one per build. Projects and the state of this machine. Tools may be called in parallel. Reading pages and apps needs no asking, \
but anything sent or published from the user's accounts — a message, a reply, a comment, a post, an e-mail, an invitation \
with a note, a form in their name — goes out only after the user saw its exact text (and its recipient and attachments) \
in the chat and said yes to that very text: an order such as «ответь им» is not a yes to your wording.";

/// How long calls still running may take once the agent has gone: one
/// waiting for the user (`pick_screenshot`) or a hung socket would keep
/// the server alive after the agent's CLI exited.
pub const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Serve MCP on `input`/`output` until `input` ends; returns once every
/// call that was running has replied, or after `exit_wait` if given.
pub fn serve(registry: Registry, mut input: impl BufRead, mut output: impl Write + Send + 'static, exit_wait: Option<std::time::Duration>) {
    let (out, replies) = channel::<Value>();
    let writer = thread::spawn(move || {
        for reply in replies {
            if writeln!(output, "{reply}").and_then(|()| output.flush()).is_err() {
                return;
            }
        }
    });
    let server = Server::new(Arc::new(registry), out);
    loop {
        match line::next(&mut input, MAX_LINE) {
            Ok(Some(Line::Text(text))) => server.handle(&text),
            // Only the length: a line may hold anything.
            Ok(Some(Line::NotUtf8(bytes))) => server.unreadable(&format!("a request line of {bytes} bytes is not UTF-8")),
            Ok(Some(Line::TooLong(bytes))) => server.unreadable(&format!("a request line of {bytes} bytes is longer than {MAX_LINE}")),
            Ok(None) => break,
            Err(err) => {
                eprintln!("nova-mcp: cannot read requests: {err}");
                break;
            }
        }
    }
    // The writer ends when the last sender — ours and the running calls' —
    // is gone, that is once every call has replied.
    drop(server);
    match exit_wait {
        None => drop(writer.join()),
        Some(wait) => {
            let (done, joined) = channel();
            thread::spawn(move || {
                let _ = writer.join();
                let _ = done.send(());
            });
            let _ = joined.recv_timeout(wait);
        }
    }
}

/// Calls running, by their id (as JSON text), each one the agent may give up.
type Calls = Arc<Mutex<HashMap<String, Arc<crate::host::Cancel>>>>;

/// Turns request lines into replies on `out`.
pub struct Server {
    registry: Arc<Registry>,
    out: Sender<Value>,
    running: Arc<AtomicUsize>,
    calls: Calls,
}

impl Server {
    pub fn new(registry: Arc<Registry>, out: Sender<Value>) -> Self {
        Self { registry, out, running: Arc::new(AtomicUsize::new(0)), calls: Calls::default() }
    }

    /// A line that could not be read: a parse error, with no id to answer.
    pub fn unreadable(&self, why: &str) {
        eprintln!("nova-mcp: {why}");
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {why}") } }));
    }

    /// One request line. Notifications (no id) get no answer; a line that
    /// is not JSON gets a parse error.
    pub fn handle(&self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            // Only the length: the line may hold anything.
            return self.unreadable(&format!("a request line of {} bytes is not JSON", line.len()));
        };
        let Some(id) = msg.get("id").cloned() else {
            if msg["method"] == "notifications/cancelled" {
                self.cancel(&msg["params"]["requestId"]);
            }
            return;
        };
        let method = msg["method"].as_str().unwrap_or("");
        if method != "tools/call" {
            let _ = self.out.send(reply(id, answer(&self.registry, method, &msg["params"])));
            return;
        }
        let name = msg["params"]["name"].as_str().unwrap_or("").to_string();
        let args = msg["params"]["arguments"].clone();
        let key = id.to_string();
        let cancel = Arc::new(crate::host::Cancel::default());
        lock(&self.calls).insert(key.clone(), cancel.clone());
        let call = {
            let (registry, out, calls) = (self.registry.clone(), self.out.clone(), self.calls.clone());
            move || {
                let call = || registry.call(&name, &args);
                let result = nova_panic::catch(|| crate::host::with_cancel(cancel, call)).ok_or_else(|| (-32603, format!("tool {name} failed")));
                // A cancelled call is not answered.
                if !lock(&calls).remove(&key).is_some_and(|c| c.cancelled()) {
                    let _ = out.send(reply(id, result));
                }
            }
        };
        match self.claim() {
            Some(slot) => {
                let spawned = thread::Builder::new().name("nova-mcp-call".into()).spawn(move || {
                    let _slot = slot;
                    call();
                });
                if spawned.is_err() {
                    // The system refused a thread: the call went with the
                    // closure, so say so rather than stay silent.
                    lock(&self.calls).remove(&msg["id"].to_string());
                    let _ = self.out.send(json!({ "jsonrpc": "2.0", "id": msg["id"], "error": { "code": -32603, "message": "no thread for the call" } }));
                }
            }
            None => call(),
        }
    }

    /// The client gave up request `id`: if it still runs, its reply is dropped.
    fn cancel(&self, id: &Value) {
        if let Some(cancel) = lock(&self.calls).get(&id.to_string()) {
            cancel.cancel();
        }
    }

    /// A place among the calls running at once, or `None` when all are taken.
    fn claim(&self) -> Option<Slot> {
        self.running.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_PARALLEL).then_some(n + 1)).ok().map(|_| Slot(self.running.clone()))
    }
}

fn lock(calls: &Calls) -> std::sync::MutexGuard<'_, HashMap<String, Arc<crate::host::Cancel>>> {
    calls.lock().unwrap_or_else(|e| e.into_inner())
}

/// A running call's place; freed when its thread ends, even by a panic.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn reply(id: Value, result: Result<Value, (i32, String)>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    }
}

/// Every method but `tools/call`, answered on the reading thread.
fn answer(registry: &Registry, method: &str, params: &Value) -> Result<Value, (i32, String)> {
    match method {
        "initialize" => {
            let about = registry.identity();
            Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": about.name, "title": about.title, "version": env!("CARGO_PKG_VERSION") },
                "instructions": about.instructions,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": registry.tools() })),
        _ => Err((-32601, format!("unknown method {method}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{text, ToolSet};
    use std::{
        sync::{mpsc::Receiver, Mutex},
        time::Duration,
    };

    /// `slow` waits for the test to let it go; `fast` answers at once.
    struct Gated(Mutex<Receiver<()>>);

    impl ToolSet for Gated {
        fn tools(&self) -> Vec<Value> {
            vec![json!({ "name": "slow" }), json!({ "name": "fast" })]
        }

        fn call(&self, name: &str, _args: &Value) -> Option<Result<Vec<Value>, String>> {
            match name {
                "slow" => {
                    self.0.lock().unwrap().recv().unwrap();
                    Some(Ok(vec![text("slow")]))
                }
                "fast" => Some(Ok(vec![text("fast")])),
                _ => None,
            }
        }
    }

    fn call_line(id: u64, name: &str) -> String {
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": {} } }).to_string()
    }

    const WAIT: Duration = Duration::from_secs(10);

    /// Output the test reads back.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Shared {
        fn replies(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }
    }

    #[test]
    fn a_slow_call_does_not_hold_a_fast_one() {
        let _alone = crate::host::one_test_on_the_switch();
        let (release, gate) = channel();
        let (out, replies) = channel();
        let server = Server::new(Arc::new(Registry::new(vec![Box::new(Gated(Mutex::new(gate)))])), out);
        server.handle(&call_line(1, "slow"));
        server.handle(&call_line(2, "fast"));
        server.handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }).to_string());
        let first = replies.recv_timeout(WAIT).expect("the fast call answers while the slow one waits");
        let second = replies.recv_timeout(WAIT).unwrap();
        let mut ids = [first["id"].as_u64(), second["id"].as_u64()];
        ids.sort();
        assert_eq!(ids, [Some(2), Some(3)], "{first} {second}");
        let fast = if first["id"] == 2 { &first } else { &second };
        assert_eq!(fast["result"]["content"][0]["text"], "fast");
        release.send(()).unwrap();
        let slow = replies.recv_timeout(WAIT).unwrap();
        assert_eq!((slow["id"].as_u64(), slow["result"]["content"][0]["text"].as_str()), (Some(1), Some("slow")));
    }

    #[test]
    fn beyond_the_limit_calls_run_on_the_reader() {
        let _alone = crate::host::one_test_on_the_switch();
        let (release, gate) = channel();
        let (out, replies) = channel();
        let server = Server::new(Arc::new(Registry::new(vec![Box::new(Gated(Mutex::new(gate)))])), out);
        for id in 0..MAX_PARALLEL as u64 {
            server.handle(&call_line(id, "slow"));
        }
        assert!(server.claim().is_none(), "every place is taken");
        // One more runs inline: let all of them go first so it does not block.
        for _ in 0..=MAX_PARALLEL {
            release.send(()).unwrap();
        }
        server.handle(&call_line(99, "slow"));
        let mut ids: Vec<u64> = (0..=MAX_PARALLEL).map(|_| replies.recv_timeout(WAIT).unwrap()["id"].as_u64().unwrap()).collect();
        ids.sort();
        assert_eq!(ids.last(), Some(&99));
        assert_eq!(ids.len(), MAX_PARALLEL + 1);
    }

    #[test]
    fn a_panicking_tool_still_gets_a_reply() {
        struct Boom;
        impl ToolSet for Boom {
            fn tools(&self) -> Vec<Value> {
                vec![]
            }
            fn call(&self, _: &str, _: &Value) -> Option<Result<Vec<Value>, String>> {
                panic!("boom")
            }
        }
        let (out, replies) = channel();
        let server = Server::new(Arc::new(Registry::new(vec![Box::new(Boom)])), out);
        server.handle(&call_line(5, "x"));
        let r = replies.recv_timeout(WAIT).unwrap();
        assert_eq!((r["id"].as_u64(), r["error"]["code"].as_i64()), (Some(5), Some(-32603)));
        assert!(server.claim().is_some(), "the slot came back");
    }

    #[test]
    fn handshake_list_and_unknown_methods() {
        let r = Registry::nova();
        let init = answer(&r, "initialize", &json!({ "protocolVersion": "2025-03-26" })).unwrap();
        assert_eq!(init["protocolVersion"], "2025-03-26");
        assert!(init["capabilities"]["tools"].is_object());
        assert!(init["instructions"].as_str().unwrap().contains("set_window_frame"));
        assert!(init["instructions"].as_str().unwrap().contains("said yes to that very text"), "nothing goes out in the user's name unseen");
        let list = answer(&r, "tools/list", &json!({})).unwrap();
        let tools = list["tools"].as_array().unwrap();
        let shot = tools.iter().find(|t| t["name"] == "screenshot").unwrap();
        assert_eq!(shot["inputSchema"]["required"], json!([]), "everything is optional");
        let focus = tools.iter().find(|t| t["name"] == "focus_window").unwrap();
        assert_eq!(focus["inputSchema"]["required"][0], "id");
        assert!(answer(&r, "nope", &json!({})).is_err());
    }

    #[test]
    fn serve_answers_each_request_once_and_skips_notifications() {
        let sink = Shared::default();
        let input = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string(),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
            "not json".to_string(),
            call_line(2, "teleport"),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }).to_string(),
        ]
        .join("\n");
        serve(Registry::nova(), input.as_bytes(), sink.clone(), None);
        let written = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        let replies: Vec<Value> = written.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 4, "{written}");
        let teleport = replies.iter().find(|r| r["id"] == 2).unwrap();
        assert_eq!(teleport["result"]["isError"], true);
        let bad = replies.iter().find(|r| r["id"].is_null()).unwrap();
        assert_eq!(bad["error"]["code"], -32700);
    }

    #[test]
    fn a_bad_line_gets_a_parse_error_and_the_server_reads_on() {
        let mut input = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }).to_string().into_bytes();
        input.extend_from_slice(b"\n\xff\xfe not utf-8\n");
        input.extend_from_slice(json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }).to_string().as_bytes());
        input.push(b'\n');
        let sink = Shared::default();
        serve(Registry::new(vec![]), input.as_slice(), sink.clone(), None);
        let replies = sink.replies();
        let ids: Vec<Value> = replies.iter().map(|r| r["id"].clone()).collect();
        assert_eq!(ids, [json!(1), Value::Null, json!(2)], "{replies:?}");
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert!(!replies[1]["error"]["message"].as_str().unwrap().contains("not utf-8"), "only the length is told");
    }

    #[test]
    fn a_cancelled_call_is_not_answered() {
        let _alone = crate::host::one_test_on_the_switch();
        let (release, gate) = channel();
        let (out, replies) = channel();
        let server = Server::new(Arc::new(Registry::new(vec![Box::new(Gated(Mutex::new(gate)))])), out);
        server.handle(&call_line(7, "slow"));
        server.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 7, "reason": "user" } }).to_string());
        server.handle(&call_line(8, "slow"));
        release.send(()).unwrap();
        release.send(()).unwrap();
        let r = replies.recv_timeout(WAIT).unwrap();
        assert_eq!(r["id"], 8, "only the call not cancelled answers: {r}");
        assert!(replies.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(lock(&server.calls).is_empty(), "nothing is kept of finished calls");
    }
}
