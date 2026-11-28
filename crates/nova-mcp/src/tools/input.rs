// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's hands: move the pointer, click, drag, scroll, type and
//! press keys the way a person does, through NovaOS's own input path
//! (`gesture` on the control socket), then wait for the screen to settle.
//! Any app takes this input as a person's; the user can take over at any
//! moment by touching the mouse or the keyboard.
//!
//! A [`Watcher`] (a test session's recorder, the screen recordings) hears
//! of every gesture once it is done; the hands do not know who listens.

use super::{aim, keyboard, manner::Manner, text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Button, Gesture, GestureOutcome, Pace, Point, Size, DEFAULT_QUIET_MS, DEFAULT_SETTLE_TIMEOUT_MS};
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

macro_rules! coords {
    () => {
        " x, y: logical desktop pixels, as windows and outputs give frames — or, with shot, the pixels of that screenshot's picture as you saw it: \
         the tool works out the desktop point itself (scale, window place, shadow) and follows a window that moved since; never convert by hand."
    };
}
macro_rules! after {
    () => {
        " Afterwards call wait_settled, then screenshot, to see what it did."
    };
}
const PACE: &str = "human (moves and types like a person), fast, or instant (jumps, no human timing). Left out: the manner of \
    work_mode — instant at work, human during a test session, a screen recording or when the user asked for a \
    person's manner.";
const PROFILE: &str = "The person: normal, fast, careful or elderly (overrides pace).";
const SEED: &str = "Seed of the human randomness: the same seed repeats the same movement.";
const TARGET: &str = "Size of the thing aimed at, logical pixels: a small far target takes longer, as for a person.";
const WINDOW_KEYS: &str = "The window the keys must go to (id from windows): waited for up to 3 s to take the keyboard (a click's focus \
    lands a moment later), else refused with nothing pressed (ctrl+a or delete in the wrong window do harm)";
const AGAIN: &str = "The same text was just typed into this window and is really missing: type it once more (else refused as a blind retry)";
const AREA: &str = "Only changes inside this part of the screen count: {x, y, w, h}, desktop pixels, or the pixels of a screenshot with shot";
const MIN_PX: &str = "Without window: a window's redraw smaller than this many pixels² does not count (2500 by default, about 50×50; \
    0 counts every change)";
const SHOT: &str = "The number of a screenshot (its reply says it): x, y are pixels of that picture";
const AIM_TEXT: &str = "Instead of x, y: words on the screen to click (read by OCR, case and punctuation aside), e.g. «Принять»; \
    several places saying them are listed to choose with nth. Prefer ui_act or browser_click where an app has elements.";

/// Told of every gesture of the hands once it is done (or failed), on the
/// call's thread, before the tool replies: keep it short.
pub trait Watcher: Send + Sync {
    /// `tool` with its `args` took `took`; the outcome, or why it failed.
    fn acted(&self, tool: &str, args: &Value, took: Duration, outcome: Result<&GestureOutcome, &str>);
}

/// Several watchers, each told of every gesture in turn.
pub struct Watchers(pub Vec<Arc<dyn Watcher>>);

impl Watcher for Watchers {
    fn acted(&self, tool: &str, args: &Value, took: Duration, outcome: Result<&GestureOutcome, &str>) {
        for w in &self.0 {
            w.acted(tool, args, took, outcome);
        }
    }
}

/// The hands, who watches them, and the manner that sets their pace when
/// a call names none.
#[derive(Default)]
pub struct Input {
    watcher: Option<Arc<dyn Watcher>>,
    manner: Arc<Manner>,
    /// The last text typed whole, against blind retries ([`keyboard::Memory`]).
    typed: keyboard::Memory,
}

impl Input {
    pub fn watched(watcher: Arc<dyn Watcher>, manner: Arc<Manner>) -> Self {
        Self { watcher: Some(watcher), manner, typed: keyboard::Memory::default() }
    }

    pub fn manner(&self) -> &Manner {
        &self.manner
    }

    /// Do `gesture` for another tool (`name`, called with `args`) at `pace`:
    /// a test session and a recording hear it as they hear the hands' own.
    pub fn perform(
        &self,
        name: &str,
        gesture: Gesture,
        pace: Pace,
        profile: Option<String>,
        seed: Option<u64>,
        args: &Value,
    ) -> Result<GestureOutcome, String> {
        let start = Instant::now();
        let outcome = connect().and_then(|mut c| c.gesture(gesture, pace, profile, seed).map_err(nova));
        if let Some(w) = &self.watcher {
            w.acted(name, args, start.elapsed(), outcome.as_ref().map_err(String::as_str));
        }
        outcome
    }
}

impl ToolSet for Input {
    fn tools(&self) -> Vec<Value> {
        let acting = |t: Tool| t.optional("pace", "string", PACE).optional("profile", "string", PROFILE).optional("seed", "integer", SEED).json();
        vec![
            acting(
                Tool::new("pointer_move", concat!("Move the mouse pointer to a point of the desktop: at the human pace with a human hand (an arc that speeds up and slows down, sometimes overshooting a little), at instant straight there.", coords!(), after!()))
                    .optional("x", "number", "Desktop x (or the picture's, with shot)")
                    .optional("y", "number", "Desktop y (or the picture's, with shot)")
                    .optional("shot", "integer", SHOT)
                    .optional("text", "string", AIM_TEXT)
                    .optional("window", "integer", "With text: look for it only in this window")
                    .optional("nth", "integer", "With text: which of several places, from 1")
                    .optional("target_w", "number", TARGET)
                    .optional("target_h", "number", TARGET),
            ),
            acting(
                Tool::new("click", concat!("Move the pointer to a point and click there: left button unless told otherwise, count 2 for a double click. The click focuses and raises the window under it.", coords!(), after!()))
                    .optional("x", "number", "Desktop x (or the picture's, with shot)")
                    .optional("y", "number", "Desktop y (or the picture's, with shot)")
                    .optional("shot", "integer", SHOT)
                    .optional("text", "string", AIM_TEXT)
                    .optional("window", "integer", "With text: look for it only in this window")
                    .optional("nth", "integer", "With text: which of several places, from 1, top to bottom")
                    .optional("button", "string", "left (default), right or middle")
                    .optional("count", "integer", "Clicks: 1 (default), 2 for a double click")
                    .optional("target_w", "number", TARGET)
                    .optional("target_h", "number", TARGET),
            ),
            acting(
                Tool::new("drag", concat!("Press a mouse button at one point, move to another while holding it and let go: move a window by its title bar, select text, drag a file or a slider.", coords!(), after!()))
                    .arg("from_x", "number", "Desktop x where the drag starts")
                    .arg("from_y", "number", "Desktop y where the drag starts")
                    .arg("to_x", "number", "Desktop x where it ends")
                    .arg("to_y", "number", "Desktop y where it ends")
                    .optional("shot", "integer", SHOT)
                    .optional("button", "string", "left (default), right or middle"),
            ),
            acting(
                Tool::new("scroll", concat!("Move the pointer to a point and turn the mouse wheel there: dy > 0 scrolls down, dy < 0 up, dx > 0 right; counted in wheel notches (about 3 lines each). smooth: a touchpad-like smooth scroll instead.", coords!(), after!()))
                    .arg("x", "number", "Desktop x (or the picture's, with shot)")
                    .arg("y", "number", "Desktop y (or the picture's, with shot)")
                    .optional("shot", "integer", SHOT)
                    .optional("dy", "integer", "Notches down (negative: up)")
                    .optional("dx", "integer", "Notches right (negative: left)")
                    .optional("smooth", "boolean", "Smooth scrolling instead of wheel notches"),
            ),
            acting(
                Tool::new("swipe", concat!("Swipe fingers on a touchpad, as a Magic Trackpad does: three or four fingers sideways slide the desktops (dx < 0, fingers to the left, brings the desktop on the right; about 400 units a desktop). The desktops follow the fingers and settle on the nearer one, or with flick: true on the next one in the fingers' direction. The pointer stays where it is.", after!()))
                    .arg("dx", "number", "Fingers' travel sideways, touchpad units (negative: to the left)")
                    .optional("dy", "number", "Fingers' travel down (negative: up)")
                    .optional("fingers", "integer", "3 (default) or 4")
                    .optional("flick", "boolean", "Lift the fingers still speeding up")
                    .optional("ms", "integer", "How long the fingers take (a slow drag: 800 and more)"),
            ),
            acting(
                Tool::new("type_text", concat!("Type text on the keyboard into the focused window, key by key with a person's rhythm; \\n is Enter, \\t is Tab. \
                    Letters of another keyboard layout of this computer (Cyrillic, …) switch the layout first and back after. Text with a character no \
                    layout has is refused before anything is typed. Click the field first, wait_settled on its window, then type; give window so \
                    nothing is typed elsewhere. Typing stops at once if the keyboard goes to another window, and the reply says how much was typed \
                    and where the keyboard is: never retype blindly, look first.", after!()))
                    .arg("text", "string", "What to type")
                    .optional("window", "integer", WINDOW_KEYS)
                    .optional("again", "boolean", AGAIN),
            ),
            acting(
                Tool::new("press_keys", concat!("Press a key or a key combination, as a person does: modifiers first, released in reverse. Examples: enter, escape, tab, backspace, ctrl+c, ctrl+shift+t, alt+f4, super, f5, left, pagedown. Letters are physical keys of a US board (ctrl+t is the T key in every layout). Goes through NovaOS's shortcuts, so super+space and the like work.", after!()))
                    .arg("combo", "string", "Keys joined by +")
                    .optional("window", "integer", WINDOW_KEYS),
            ),
            Tool::new("wait_settled", "Wait until nothing on the screen changes for quiet_ms (400 by default), up to timeout_ms (10000): call it \
                after acting and before a screenshot, so the screenshot shows the result rather than an animation half way. Says whether the \
                screen settled and how long it took. Small redraws (a clock, a blinking caret, a spinner: under min_px) never keep it waiting. \
                Give window to wait for that window alone (a page loading in Chrome, a chat in Telegram), or area for one part of the screen \
                (a dialog, a list being filled): videos and graphs elsewhere then do not keep it waiting either.")
                .optional("window", "integer", "Only this window counts (id from windows): its frames and its answer to a resize")
                .optional("area", "object", AREA)
                .optional("shot", "integer", "With area: its x, y, w, h are pixels of this screenshot's picture")
                .optional("min_px", "integer", MIN_PX)
                .optional("quiet_ms", "integer", "How long the screen must stay still, ms")
                .optional("timeout_ms", "integer", "How long to wait at most, ms (10000 by default, up to 120000)")
                .read_only()
                .json(),
            Tool::new("pointer_position", "Where the mouse pointer is now, in logical desktop pixels, and on which monitor.").read_only().json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "wait_settled" => wait_settled(args),
            "pointer_position" => connect().and_then(|mut c| c.pointer_position().map_err(nova)).map(|(x, y, output)| format!("The pointer is at {} on {output}.", point(x, y))),
            _ if ACTING.contains(&name) => self.aimed(name, args),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

impl Input {
    /// An acting tool's call: its points aimed ([`aim`]), the keyboard's
    /// window checked for typing, the gesture done, and how it went.
    fn aimed(&self, name: &str, args: &Value) -> Result<String, String> {
        let (args, aimed) = if matches!(name, "click" | "pointer_move" | "scroll" | "drag") { aim::resolve(name, args)? } else { (args.clone(), None) };
        let keys = matches!(name, "type_text" | "press_keys");
        if keys {
            if let Some(want) = args["window"].as_u64() {
                keyboard::wait_for(want)?;
            }
        }
        let typing = (name == "type_text").then(|| args["text"].as_str().unwrap_or_default().to_string());
        let target = match &typing {
            Some(text) => {
                let target = keyboard::focused()?;
                self.typed.check(text, target.as_ref(), args["again"] == true, Instant::now())?;
                target
            }
            None => None,
        };
        let g = build(name, &args)?;
        let (pace, profile, seed) = manner(&args, self.manner.mode().pace())?;
        let outcome = self.perform(name, g, pace, profile, seed, &args);
        if let Some(text) = &typing {
            match &outcome {
                Ok(o) if o.completed => self.typed.typed(text, target.as_ref().map(|w| w.id), Instant::now()),
                _ => self.typed.forget(),
            }
        }
        let mut said = outcome_text(&outcome?);
        if let Some(aimed) = aimed {
            said = format!("{aimed}. {said}");
        }
        if keys {
            if let Ok(Some(w)) = keyboard::focused() {
                said.push_str(&format!(" The keyboard is in window {} «{}» ({}).", w.id, w.title, w.app_id));
            }
        }
        Ok(said)
    }
}

/// The tools that act with a gesture.
const ACTING: [&str; 7] = ["pointer_move", "click", "drag", "scroll", "swipe", "type_text", "press_keys"];

/// The gesture a tool call asks for; `None`: not one of the acting tools.
#[cfg(test)]
fn gesture(name: &str, args: &Value) -> Option<Result<Gesture, String>> {
    ACTING.contains(&name).then(|| build(name, args))
}

fn build(name: &str, args: &Value) -> Result<Gesture, String> {
    let a = Args(args);
    let at = |x: &str, y: &str| -> Result<Point, String> { Ok(Point::new(a.number(x)?, a.number(y)?)) };
    let target = || Size::new(opt_number(args, "target_w").unwrap_or(0.0), opt_number(args, "target_h").unwrap_or(0.0));
    Ok(match name {
        "pointer_move" => Gesture::Move { to: at("x", "y")?, target: target() },
        "click" => Gesture::Click { at: at("x", "y")?, target: target(), button: button(args)?, count: args["count"].as_u64().unwrap_or(1).clamp(1, 3) as u32 },
        "drag" => Gesture::Drag { from: at("from_x", "from_y")?, to: at("to_x", "to_y")?, button: button(args)? },
        "scroll" => {
            let (dx, dy) = (args["dx"].as_i64().unwrap_or(0), args["dy"].as_i64().unwrap_or(0));
            if dx == 0 && dy == 0 {
                return Err("give dy (notches down, negative up) or dx".into());
            }
            Gesture::Scroll { at: at("x", "y")?, dx: dx.clamp(-100, 100) as i32, dy: dy.clamp(-100, 100) as i32, smooth: args["smooth"].as_bool().unwrap_or(false) }
        }
        "swipe" => Gesture::Swipe {
            fingers: args["fingers"].as_u64().unwrap_or(3).clamp(1, 5) as u32,
            dx: a.number("dx")?,
            dy: opt_number(args, "dy").unwrap_or(0.0),
            flick: args["flick"].as_bool().unwrap_or(false),
            ms: args["ms"].as_u64(),
        },
        "type_text" => Gesture::Type { text: a.text("text")? },
        _ => Gesture::Keys { combo: a.text("combo")? },
    })
}

fn opt_number(args: &Value, key: &str) -> Option<f64> {
    args[key].as_f64()
}

fn button(args: &Value) -> Result<Button, String> {
    match args["button"].as_str().unwrap_or("left") {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(format!("button is left, right or middle, not {other}")),
    }
}

/// Pace, profile and seed of an acting call; `usual`: the pace when it
/// names none (a profile is a person: the human pace).
pub fn manner(args: &Value, usual: Pace) -> Result<(Pace, Option<String>, Option<u64>), String> {
    let pace = match args["pace"].as_str() {
        None if args["profile"].is_string() => Pace::Human,
        None => usual,
        Some("human") => Pace::Human,
        Some("fast") => Pace::Fast,
        Some("instant") => Pace::Instant,
        Some(other) => return Err(format!("pace is human, fast or instant, not {other}")),
    };
    Ok((pace, args["profile"].as_str().map(str::to_string), args["seed"].as_u64()))
}

/// What the agent reads after a gesture.
fn outcome_text(o: &GestureOutcome) -> String {
    let at = point(o.pointer.0, o.pointer.1);
    match &o.interrupted {
        None => format!("Done; the pointer is at {at}."),
        Some(why) if why == "the user took over" => format!("Stopped: the user took over the mouse or keyboard (the pointer is at {at}). Wait for them before acting again, or ask what they want."),
        Some(why) => format!("Stopped: {why} (the pointer is at {at})."),
    }
}

/// Redraws of a window smaller than this (logical pixels²) do not keep a
/// wait for the screen or an area going, unless told otherwise: about
/// 50×50, above the seconds of a clock (60×16), a caret and a loading
/// spinner (24×24), below a line of text arriving or a dialog opening.
/// Without it the whole-screen wait almost never settled (16.11): the
/// clock, the load graph and a chat's typing dots kept it going.
const SMALL_PX: u64 = 2500;

fn wait_settled(args: &Value) -> Result<String, String> {
    let quiet = args["quiet_ms"].as_u64().unwrap_or(DEFAULT_QUIET_MS).min(60_000);
    let timeout = args["timeout_ms"].as_u64().unwrap_or(DEFAULT_SETTLE_TIMEOUT_MS).min(120_000);
    let window = args["window"].as_u64();
    let area = aim::area(args)?;
    if window.is_some() && area.is_some() {
        return Err("wait for a window or for an area, not both".into());
    }
    let min_px = args["min_px"].as_u64().unwrap_or(SMALL_PX).min(u32::MAX as u64) as u32;
    let mut c = connect()?;
    let (settled, waited, changing) = match window {
        Some(id) => c.wait_window_settled(id, quiet, timeout),
        None if area.is_none() && min_px == 0 => c.wait_settled_why(quiet, timeout),
        None => c.wait_area_settled(area, min_px, quiet, timeout),
    }
    .map_err(nova)?;
    let what = match (window, area) {
        (Some(id), _) => format!("Window {id}"),
        (None, Some(a)) => format!("The area {},{} {}×{}", a.x.round(), a.y.round(), a.w.round(), a.h.round()),
        (None, None) => "The screen".to_string(),
    };
    Ok(settled_text(&what, window.is_none() && area.is_none(), quiet, settled, waited, changing))
}

fn settled_text(what: &str, whole: bool, quiet: u64, settled: bool, waited: u64, changing: Option<String>) -> String {
    if settled {
        format!("{what} settled (nothing changed for {quiet} ms; waited {waited} ms).")
    } else {
        let why = changing.map_or("an animation, a video or a loading app".to_string(), |w| format!("last: {w}"));
        let hint = if whole { " To wait for the window you act on alone, give window (or area for a part of the screen)." } else { "" };
        format!("{what} was still changing after {waited} ms ({why}); a screenshot shows it as it is now.{hint}")
    }
}

fn point(x: f64, y: f64) -> String {
    format!("{},{}", x.round() as i64, y.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calls_become_gestures() {
        let g = |name: &str, args: Value| gesture(name, &args).unwrap();
        assert_eq!(g("click", json!({"x": 10, "y": 20.5, "count": 2, "button": "right", "target_w": 80, "target_h": 24})), Ok(Gesture::Click { at: Point::new(10.0, 20.5), target: Size::new(80.0, 24.0), button: Button::Right, count: 2 }));
        assert_eq!(g("pointer_move", json!({"x": 1, "y": 2})), Ok(Gesture::Move { to: Point::new(1.0, 2.0), target: Size::POINT }));
        assert_eq!(g("drag", json!({"from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4})), Ok(Gesture::Drag { from: Point::new(1.0, 2.0), to: Point::new(3.0, 4.0), button: Button::Left }));
        assert_eq!(g("scroll", json!({"x": 1, "y": 2, "dy": -3})), Ok(Gesture::Scroll { at: Point::new(1.0, 2.0), dx: 0, dy: -3, smooth: false }));
        assert_eq!(g("type_text", json!({"text": "Привет"})), Ok(Gesture::Type { text: "Привет".into() }));
        assert_eq!(g("press_keys", json!({"combo": "ctrl+shift+t"})), Ok(Gesture::Keys { combo: "ctrl+shift+t".into() }));
        assert!(g("click", json!({"x": 1})).is_err());
        assert!(g("click", json!({"x": 1, "y": 1, "button": "side"})).is_err());
        assert!(g("scroll", json!({"x": 1, "y": 2})).is_err(), "no direction");
        assert_eq!(g("swipe", json!({"dx": -400})), Ok(Gesture::Swipe { fingers: 3, dx: -400.0, dy: 0.0, flick: false, ms: None }));
        assert_eq!(g("swipe", json!({"dx": 120, "fingers": 4, "flick": true})), Ok(Gesture::Swipe { fingers: 4, dx: 120.0, dy: 0.0, flick: true, ms: None }));
        assert!(g("swipe", json!({})).is_err(), "no travel");
        assert!(gesture("windows", &json!({})).is_none(), "not a hands tool");
    }

    #[test]
    fn manner_and_outcomes() {
        assert_eq!(manner(&json!({}), Pace::Instant), Ok((Pace::Instant, None, None)), "at work the hands land at once");
        assert_eq!(manner(&json!({}), Pace::Human), Ok((Pace::Human, None, None)));
        assert_eq!(manner(&json!({"profile": "elderly"}), Pace::Instant), Ok((Pace::Human, Some("elderly".into()), None)), "a person's profile is a person's pace");
        assert_eq!(manner(&json!({"pace": "fast", "profile": "elderly", "seed": 5}), Pace::Instant), Ok((Pace::Fast, Some("elderly".into()), Some(5))));
        assert!(manner(&json!({"pace": "slow"}), Pace::Instant).is_err());
        assert_eq!(outcome_text(&GestureOutcome { completed: true, interrupted: None, pointer: (10.4, 20.6) }), "Done; the pointer is at 10,21.");
        assert!(outcome_text(&GestureOutcome { completed: false, interrupted: Some("the user took over".into()), pointer: (0.0, 0.0) }).starts_with("Stopped: the user took over"));
    }

    #[test]
    fn a_wait_for_one_window_says_so() {
        assert_eq!(settled_text("Window 7", false, 400, true, 420, None), "Window 7 settled (nothing changed for 400 ms; waited 420 ms).");
        let all = settled_text("The screen", true, 400, false, 10_000, Some("drew nova-monitor".into()));
        assert!(all.contains("last: drew nova-monitor") && all.contains("give window"), "{all}");
        assert!(!settled_text("Window 7", false, 400, false, 10_000, None).contains("give window"));
    }

    #[test]
    fn hands_aim_with_shot_or_text_and_type_into_a_window() {
        let tools = Input::default().tools();
        let props = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"]["properties"].clone();
        for name in ["click", "pointer_move", "scroll", "drag"] {
            assert!(props(name)["shot"].is_object(), "{name}");
        }
        assert!(props("click")["text"].is_object() && props("click")["nth"].is_object());
        assert!(props("type_text")["window"].is_object() && props("press_keys")["window"].is_object() && props("wait_settled")["window"].is_object());
        let required = tools.iter().find(|t| t["name"] == "click").unwrap()["inputSchema"]["required"].clone();
        assert!(!required.as_array().is_some_and(|r| r.iter().any(|v| v == "x")), "a click by text needs no x");
    }

    #[test]
    fn every_acting_tool_takes_pace_profile_and_seed() {
        for tool in Input::default().tools() {
            let name = tool["name"].as_str().unwrap();
            let props = &tool["inputSchema"]["properties"];
            let acting = !matches!(name, "wait_settled" | "pointer_position");
            assert_eq!(props["pace"].is_object(), acting, "{name}");
            assert_eq!(props["seed"].is_object(), acting, "{name}");
        }
    }
}
