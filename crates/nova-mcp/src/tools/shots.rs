// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshotter for agents: everything the user does with ⇧⊞3/4/5
//! and «Разметка», an agent can do too — see the screen, a monitor, an
//! area or a window (and keep the picture as the user's are kept), ask
//! the user to point at something, draw arrows, boxes and text on a
//! screenshot, open it in «Разметка», put it on the clipboard.

#[cfg(test)]
mod fake;
mod publish;

use super::{text, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Frame, PickMode, Request};
use nova_shot::{
    export, image as picture,
    mark::{Rgba, Shape, Width, PALETTE},
    Document, Fonts, Head, TextFrame,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Longest side of a picture unless the agent asks otherwise: enough to
/// read the screen, far smaller than a 4K PNG.
const SHOT_SIZE: u32 = 1280;
const SHOT_SIZES: std::ops::RangeInclusive<u64> = 400..=2560;
/// Text of marks: the shell's typeface.
const FONT: &str = "Inter";
/// After the name of a new screenshot marked up at once, as `marked_path` names a marked copy.
const MARKED: &str = " (пометки)";

pub struct Shots;

impl ToolSet for Shots {
    fn tools(&self) -> Vec<Value> {
        tools()
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        call(name, args)
    }
}

fn tools() -> Vec<Value> {
    let max_size = json!({ "type": "integer", "description": "Longest side of the picture you get back, 400 to 2560 pixels (default 1280)" });
    let point = json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    vec![
        json!({
            "name": "screenshot",
            "description": "See the NovaOS screen as the user sees it: the screen, one monitor, an area or one window. Use it to check what is shown before or after acting on the desktop. With save, the picture is also kept the way the user's screenshots are (their screenshots folder, a name like theirs) and you get its path: to mark it up, open it in Разметка or hand it to the user. The picture also shows in the chat of your task, with its caption: when you check work, take one at each step that matters and at the end, saying in caption what it shows.",
            "inputSchema": { "type": "object", "required": [], "properties": {
                "window": { "type": "integer", "description": "Only this window (id from the windows tool), without NovaOS's frame" },
                "frame": { "type": "boolean", "description": "With window: the window as NovaOS shows it, its frame and title bar and its shadow on transparency, as the user's ⇧⊞4 Space takes it (for showing it to people; it must be on the current desktop)" },
                "area": { "type": "object", "description": "Only this part of the desktop, in logical pixels of the desktop (as window frames are)", "required": ["x", "y", "width", "height"], "properties": {
                    "x": { "type": "number" }, "y": { "type": "number" }, "width": { "type": "number" }, "height": { "type": "number" } } },
                "monitor": { "type": "string", "description": "The whole of this monitor (its name, e.g. HDMI-A-1); without window or area, the one the user works on" },
                "cursor": { "type": "boolean", "description": "Draw the pointer too" },
                "save": { "type": "boolean", "description": "Also keep it in the user's screenshots folder and return its path" },
                "caption": { "type": "string", "description":
                    "What this picture shows or checks, in the user's language, under it in the chat: a test step, what you looked for, what came out" },
                "max_size": max_size,
                "background": { "type": "string", "description": concat!(
                    "Lay the picture on this colour, opaque: white, black, #RRGGBB, or transparent (default: as taken). The saved file is the result. ",
                    "For a picture meant for people (a post, a document, a report) use white: a framed window's shadow and corners are transparent ",
                    "and turn black in many viewers; and blur private data (e-mail, IP addresses, Wi‑Fi names, tokens)") },
                "padding": { "type": "number", "description": "A margin of the background around the picture, in logical pixels (default 0)" },
                "blur": { "type": "array", "description":
                    "Parts to pixelate so nothing there can be read: [x, y, width, height] in logical desktop pixels (as area); no raw copy is kept",
                    "items": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 } },
                "blur_px": { "type": "array", "description":
                    "The same in pixels of the picture you get back (at the same max_size): when the desktop coordinates are not known",
                    "items": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 } },
            } },
        }),
        json!({
            "name": "pick_screenshot",
            "description": "Ask the user to show you something on the screen: NovaOS's screenshot picker opens with your question on top, the user drags out an area (or clicks a window or a screen), and you get that picture and its file. It waits for the user; if they press Esc you get an error. Use it when the user should point at what they mean.",
            "inputSchema": { "type": "object", "required": [], "properties": {
                "question": { "type": "string", "description": "What to show you, shown on top of the screen, e.g. \"Выделите кнопку, которая съехала\". Write it in the user's language" },
                "mode": { "type": "string", "enum": ["area", "window", "screen"], "description": "What the user picks (default area; Space switches to a window)" },
                "max_size": max_size,
            } },
        }),
        json!({
            "name": "mark_screenshot",
            "description": "Draw on a screenshot for the user, as NovaOS's Разметка does: arrows (four heads, straight or curved), AI arrows, boxes, ovals, lines, numbered steps, text (plain, on a plate, or a callout with a tail pointing at something), blur, spotlights (everything around them dims). The result is a new PNG next to the picture; you get it back to check. Coordinates are the picture's pixels (the file's own size, not the smaller copy you were shown). Marks may reach past the picture (negative or larger coordinates): the canvas grows to hold them, filled with the colour of the picture's edge — so a small screenshot can be pointed at from outside, with text beside it. Without path, a screenshot of the screen is taken first; with a blur mark only the marked picture is kept, in the user's screenshots folder, never the screenshot unblurred.",
            "inputSchema": { "type": "object", "required": ["marks"], "properties": {
                "path": { "type": "string", "description": "The PNG to mark (absolute or ~/…); default: a new screenshot of the screen" },
                "marks": { "type": "array", "description": "What to draw, bottom to top", "items": { "type": "object", "required": ["type"], "properties": {
                    "type": { "type": "string", "enum": ["arrow", "ai_arrow", "box", "oval", "line", "step", "text", "blur", "spotlight"], "description": "arrow/ai_arrow/line: from, to; box/oval/blur/spotlight: rect; step (numbered circle): at; text: at, text (at is its top left). A spotlight dims the whole picture but its rect, under the other marks; several share one dim" },
                    "frame": { "type": "string", "enum": ["plain", "plate", "callout"], "description": "text: what it stands on — plain letters with a halo (default), a rounded plate of its colour with white or dark letters, or a callout: the plate with a tail to tip" },
                    "tip": point,
                    "head": { "type": "string", "enum": ["filled", "open", "double", "wedge"], "description": "arrow: its head — filled triangle (default), open (two strokes), double (both ends), wedge (widens from a thin tail like a brush)" },
                    "bend": { "type": "number", "description": "arrow: how far its middle is off the straight line, in lengths of the arrow, -1 to 1 (0 straight, default; 0.2 a gentle curve bulging to the left of where it points, negative to the right)" },
                    "from": point, "to": point, "at": point,
                    "rect": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "[x, y, width, height]" },
                    "text": { "type": "string" },
                    "color": { "type": "string", "description": "red (default), yellow, green, blue, black, white, or #RRGGBB" },
                    "weight": { "type": "string", "enum": ["thin", "medium", "thick"] },
                } } },
                "open": { "type": "boolean", "description": "Open the result in Разметка for the user" },
                "copy": { "type": "boolean", "description": "Put the result on the clipboard" },
                "max_size": max_size,
            } },
        }),
        json!({
            "name": "open_markup",
            "description": "Open a screenshot (PNG) in NovaOS's Разметка for the user to mark up. With ai_arrows, its AI arrows point at those places and the user's AI is asked about them at once.",
            "inputSchema": { "type": "object", "required": ["path"], "properties": {
                "path": { "type": "string", "description": "The PNG (absolute or ~/…)" },
                "ai_arrows": { "type": "array", "description": "[x1, y1, x2, y2] in the picture's pixels: from the tail to the tip", "items": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 } },
            } },
        }),
        json!({
            "name": "copy_screenshot",
            "description": "Put a PNG on the user's clipboard, with text if you give it: apps paste the picture, the text, or both (documents and mail).",
            "inputSchema": { "type": "object", "required": ["path"], "properties": {
                "path": { "type": "string", "description": "The PNG (absolute or ~/…)" },
                "text": { "type": "string", "description": "Words that go with it" },
            } },
        }),
    ]
}

/// The answer of a screenshot tool; `None`: not one of them.
fn call(name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
    Some(match name {
        "screenshot" => screenshot(args),
        "pick_screenshot" => pick(args),
        "mark_screenshot" => mark(args),
        "open_markup" => open_markup(args),
        "copy_screenshot" => copy(args),
        _ => return None,
    })
}

fn image(png_base64: String) -> Value {
    json!({ "type": "image", "data": png_base64, "mimeType": "image/png" })
}

fn max_size(args: &Value) -> Result<u32, String> {
    match &args["max_size"] {
        Value::Null => Ok(SHOT_SIZE),
        v => v.as_u64().filter(|m| SHOT_SIZES.contains(m)).map(|m| m as u32).ok_or(format!("max_size must be {} to {}", SHOT_SIZES.start(), SHOT_SIZES.end())),
    }
}

/// A path the agent gave: `~/` is home; it must be an existing PNG.
fn picture_path(args: &Value) -> Result<PathBuf, String> {
    let given = args["path"].as_str().ok_or("path must be text")?;
    let path = std::fs::canonicalize(nova_paths::xdg::expand_tilde(given)).map_err(|e| format!("{given}: {e}"))?;
    picture::png_size(&path).map_err(|e| format!("not a PNG: {e}"))?;
    Ok(path)
}

/// A line about a picture: where it is and how big, and the size shown.
fn about(what: &str, path: Option<&str>, shown: (u32, u32)) -> String {
    match path {
        Some(p) => {
            let full = picture::png_size(Path::new(p)).map_or(String::new(), |(w, h)| format!(", {w}×{h} pixels"));
            format!("{what}: `{p}`{full}. Shown here at {}×{}.", shown.0, shown.1)
        }
        None => format!("{what}, {}×{} pixels.", shown.0, shown.1),
    }
}

fn screenshot(args: &Value) -> Result<Vec<Value>, String> {
    let window = match &args["window"] {
        Value::Null => None,
        v => Some(v.as_u64().ok_or("window must be a window id")?),
    };
    let region = match &args["area"] {
        Value::Null => None,
        a => {
            let n = |k: &str| a[k].as_f64().map(|v| v as f32).ok_or(format!("area.{k} must be a number"));
            Some(Frame { x: n("x")?, y: n("y")?, w: n("width")?, h: n("height")? })
        }
    };
    let output = args["monitor"].as_str().map(String::from);
    let (cursor, save) = (args["cursor"].as_bool().unwrap_or(false), args["save"].as_bool().unwrap_or(false));
    let frame = args["frame"].as_bool().unwrap_or(false);
    let publish = publish::Publish::read(args)?;
    let req = Request::Screenshot { window, frame, region, output, path: None, cursor, max_size: Some(max_size(args)?), save };
    let shot = publish.take(&req)?;
    let what = match (window, region) {
        (Some(id), _) => format!("Screenshot of window {id}"),
        (None, Some(_)) => "Screenshot of the area".to_string(),
        (None, None) => "Screenshot of the screen".to_string(),
    };
    let mut line = about(if save { "Saved" } else { &what }, shot.path.as_deref(), (shot.width, shot.height));
    if save {
        line = format!("{what}. {line}");
    }
    // Numbered with the part of the desktop it shows: the hands click at its pixels (`shot:`).
    if let Some(area) = shot.area {
        let frame = window.map(|id| super::aim::frame_of(id).map(|f| f.map(|f| (id, f)))).transpose()?.flatten();
        line = format!("{line} {}", super::aim::remember(area, (shot.width, shot.height), frame).told());
    }
    Ok(vec![text(line), image(shot.png.ok_or("NovaOS sent no image")?)])
}

fn pick(args: &Value) -> Result<Vec<Value>, String> {
    let mode = match args["mode"].as_str() {
        None | Some("area") => PickMode::Area,
        Some("window") => PickMode::Window,
        Some("screen") => PickMode::Screen,
        Some(other) => return Err(format!("mode {other}: area, window or screen")),
    };
    let hint = args["question"].as_str().map(String::from);
    let req = Request::PickShot { mode, hint, max_size: Some(max_size(args)?) };
    let shot = connect()?.pick_shot(&req).map_err(|e| match e {
        nova_ipc::Error::Refused(why) if why.contains("cancelled") => "The user cancelled (Esc): nothing was picked.".to_string(),
        e => nova(e),
    })?;
    Ok(vec![text(about("The user picked this; saved", shot.path.as_deref(), (shot.width, shot.height))), image(shot.png.ok_or("NovaOS sent no image")?)])
}

fn open_markup(args: &Value) -> Result<Vec<Value>, String> {
    let path = picture_path(args)?;
    let arrows: Vec<[f32; 4]> = match &args["ai_arrows"] {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().map(|a| numbers::<4>(a, "ai_arrows")).collect::<Result<_, _>>()?,
        _ => return Err("ai_arrows must be a list of [x1, y1, x2, y2]".into()),
    };
    let n = arrows.len();
    connect()?.act(&Request::OpenShot { path: path.to_string_lossy().into_owned(), ai_arrows: arrows }).map_err(nova)?;
    let asked = if n > 0 { format!(", with {n} AI arrow(s): the user's AI is looking at them") } else { String::new() };
    Ok(vec![text(format!("Opened `{}` in Разметка{asked}.", path.display()))])
}

fn copy(args: &Value) -> Result<Vec<Value>, String> {
    let path = picture_path(args)?;
    let words = args["text"].as_str().map(String::from);
    let with = if words.is_some() { " with the text" } else { "" };
    connect()?.act(&Request::CopyImage { path: path.to_string_lossy().into_owned(), text: words, file: true }).map_err(nova)?;
    Ok(vec![text(format!("`{}` is on the clipboard{with}.", path.display()))])
}

fn mark(args: &Value) -> Result<Vec<Value>, String> {
    let marks = args["marks"].as_array().filter(|m| !m.is_empty()).ok_or("marks must be a list of what to draw")?;
    let shapes: Vec<(Shape, Rgba, Width)> = marks.iter().enumerate().map(|(i, m)| parse_mark(m).map_err(|e| format!("marks[{i}]: {e}"))).collect::<Result<_, _>>()?;
    let max = max_size(args)?;
    let blurs = shapes.iter().any(|(shape, ..)| matches!(shape, Shape::Blur(_)));
    let (w, h, rgba, out) = match &args["path"] {
        // A new screenshot with a blur: whole, in memory, never on the disk
        // unmarked — the picture under the blur must not stay readable anywhere.
        Value::Null if blurs => {
            let (dir, shot) = publish::take_whole(&whole_screen(None))?;
            let (w, h, rgba) = draw_image(publish::decode(&shot.png_bytes().ok_or("NovaOS sent no image")??)?, shapes, true);
            let png = picture::encode_png(w, h, &rgba)?;
            (w, h, rgba, publish::keep(&dir, MARKED, &png)?)
        }
        path => {
            let source = match path {
                Value::Null => {
                    let shot = connect()?.screenshot(&whole_screen(Some(400))).map_err(nova)?;
                    PathBuf::from(shot.path.ok_or("NovaOS kept no file")?)
                }
                _ => picture_path(args)?,
            };
            let (w, h, rgba) = draw(&source, shapes, true)?;
            let png = picture::encode_png(w, h, &rgba)?;
            let out = picture::marked_path(&source);
            nova_paths::file::write_atomic(&out, &png).map_err(|e| format!("{}: {e}", out.display()))?;
            (w, h, rgba, out)
        }
    };
    let out_text = out.to_string_lossy().into_owned();
    let mut done = vec![format!("Marked up: `{out_text}` ({w}×{h} pixels)")];
    if args["open"].as_bool().unwrap_or(false) {
        connect()?.act(&Request::OpenShot { path: out_text.clone(), ai_arrows: Vec::new() }).map_err(nova)?;
        done.push("opened in Разметка".into());
    }
    if args["copy"].as_bool().unwrap_or(false) {
        connect()?.act(&Request::CopyImage { path: out_text, text: None, file: true }).map_err(nova)?;
        done.push("on the clipboard".into());
    }
    let long = w.max(h).max(1);
    let side = |v: u32| {
        if long <= max {
            v
        } else {
            ((v as u64 * max as u64 / long as u64) as u32).max(1)
        }
    };
    let (sw, sh) = (side(w), side(h));
    let small = picture::shrink(&picture::Image { width: w, height: h, rgba }, nova_anim::RectF::new(0.0, 0.0, w as f32, h as f32), sw, sh);
    use base64::Engine;
    let shown = base64::engine::general_purpose::STANDARD.encode(picture::encode_png(sw, sh, &small)?);
    Ok(vec![text(format!("{}. Shown here at {sw}×{sh}.", done.join("; "))), image(shown)])
}

/// The whole screen, saved as the user's screenshots are, its reply at
/// `max_size`; `publish::take_whole` asks it with save off, whole.
fn whole_screen(max_size: Option<u32>) -> Request {
    Request::Screenshot { window: None, frame: false, region: None, output: None, path: None, cursor: false, max_size, save: true }
}

/// The PNG at `source` with `shapes` drawn on it as Разметка draws them:
/// (width, height, RGBA). `grow`: marks past the picture take the canvas
/// along, as in Разметка; else the picture keeps its size.
pub(crate) fn draw(source: &Path, shapes: Vec<(Shape, Rgba, Width)>, grow: bool) -> Result<(u32, u32, Vec<u8>), String> {
    Ok(draw_image(picture::load_png(source)?, shapes, grow))
}

/// [`draw`] on a picture in memory (premultiplied).
fn draw_image(image: picture::Image, shapes: Vec<(Shape, Rgba, Width)>, grow: bool) -> (u32, u32, Vec<u8>) {
    let mut doc = Document::new(image, FONT);
    for (shape, color, width) in shapes {
        doc.insert(shape, color, width);
    }
    let mut fonts = Fonts::new(FONT);
    let mut e = doc.export();
    if !grow {
        e.crop = doc.image().rect();
    }
    export::render(&e, &mut fonts)
}

/// `N` numbers from a JSON list.
fn numbers<const N: usize>(v: &Value, what: &str) -> Result<[f32; N], String> {
    let list = v.as_array().filter(|l| l.len() == N).ok_or(format!("{what}: {N} numbers"))?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(list) {
        *o = x.as_f64().ok_or(format!("{what}: {N} numbers"))? as f32;
    }
    Ok(out)
}

/// One mark of `mark_screenshot`.
fn parse_mark(m: &Value) -> Result<(Shape, Rgba, Width), String> {
    let pt = |k: &str| numbers::<2>(&m[k], k).map(|[x, y]| (x, y));
    let rect = || numbers::<4>(&m["rect"], "rect").map(|[x, y, w, h]| nova_anim::RectF::new(x.min(x + w), y.min(y + h), w.abs(), h.abs()));
    let shape = match m["type"].as_str().ok_or("type is needed")? {
        "arrow" => {
            let head = match m["head"].as_str() {
                None => Head::Filled,
                Some(h) => Head::of_key(h).ok_or(format!("head {h}: filled, open, double or wedge"))?,
            };
            let bend = match &m["bend"] {
                Value::Null => 0.0,
                b => b.as_f64().filter(|b| (-1.0..=1.0).contains(b)).ok_or("bend must be a number from -1 to 1")? as f32,
            };
            Shape::Arrow { from: pt("from")?, to: pt("to")?, head, bend }
        }
        "ai_arrow" => Shape::AiArrow { from: pt("from")?, to: pt("to")?, n: 0 },
        "line" => Shape::Line { from: pt("from")?, to: pt("to")? },
        "box" => Shape::Box(rect()?),
        "oval" => Shape::Oval(rect()?),
        "blur" => Shape::Blur(rect()?),
        "spotlight" => Shape::Spot(rect()?),
        "step" => Shape::Step { at: pt("at")?, n: m["n"].as_u64().unwrap_or(0) as u32 },
        "text" => {
            let frame = match m["frame"].as_str() {
                None => TextFrame::Plain,
                Some(f) => TextFrame::of_key(f).ok_or(format!("frame {f}: plain, plate or callout"))?,
            };
            let tip = match (&m["tip"], frame) {
                (Value::Null, TextFrame::Callout) => return Err("a callout needs tip: the point its tail points at".into()),
                (Value::Null, _) => None,
                _ => Some(pt("tip")?),
            };
            let text = m["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("text is needed")?;
            Shape::Text { at: pt("at")?, text: text.to_string(), size: (0.0, 0.0), frame, tip }
        }
        other => return Err(format!("unknown type {other}")),
    };
    let color = match m["color"].as_str() {
        None => PALETTE[0].1,
        Some(c) => color(c).ok_or(format!("color {c}: red, yellow, green, blue, black, white or #RRGGBB"))?,
    };
    let width = match m["weight"].as_str() {
        None | Some("medium") => Width::Medium,
        Some("thin") => Width::Thin,
        Some("thick") => Width::Thick,
        Some(other) => return Err(format!("weight {other}: thin, medium or thick")),
    };
    Ok((shape, color, width))
}

fn color(name: &str) -> Option<Rgba> {
    let named = ["red", "yellow", "green", "blue", "black", "white"];
    if let Some(i) = named.iter().position(|n| n.eq_ignore_ascii_case(name)) {
        return Some(PALETTE[i].1);
    }
    let hex = name.strip_prefix('#').filter(|h| h.len() == 6)?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Rgba([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_read_from_what_the_agent_wrote() {
        let (s, c, w) = parse_mark(&json!({ "type": "arrow", "from": [1, 2], "to": [30, 40], "color": "blue", "weight": "thick" })).unwrap();
        assert_eq!((s, c, w), (Shape::arrow((1.0, 2.0), (30.0, 40.0)), PALETTE[3].1, Width::Thick));
        let (s, ..) = parse_mark(&json!({ "type": "arrow", "from": [0, 0], "to": [9, 9], "head": "wedge", "bend": -0.25 })).unwrap();
        assert_eq!(s, Shape::Arrow { from: (0.0, 0.0), to: (9.0, 9.0), head: Head::Wedge, bend: -0.25 });
        let (s, ..) = parse_mark(&json!({ "type": "box", "rect": [100, 50, -40, 20] })).unwrap();
        assert_eq!(s, Shape::Box(nova_anim::RectF::new(60.0, 50.0, 40.0, 20.0)), "a negative width runs left");
        assert_eq!(parse_mark(&json!({ "type": "step", "at": [5, 5] })).unwrap().0, Shape::Step { at: (5.0, 5.0), n: 0 });
        assert_eq!(parse_mark(&json!({ "type": "spotlight", "rect": [1, 2, 3, 4] })).unwrap().0, Shape::Spot(nova_anim::RectF::new(1.0, 2.0, 3.0, 4.0)));
        let (s, ..) = parse_mark(&json!({ "type": "text", "at": [5, 5], "text": "Тут", "frame": "callout", "tip": [1, 90] })).unwrap();
        assert!(matches!(s, Shape::Text { frame: TextFrame::Callout, tip: Some((1.0, 90.0)), .. }));
        assert_eq!(color("#102030"), Some(Rgba([0x10, 0x20, 0x30, 255])));
        for bad in [json!({ "type": "arrow", "from": [1] }), json!({ "type": "arrow", "from": [1, 1], "to": [2, 2], "head": "star" }), json!({ "type": "arrow", "from": [1, 1], "to": [2, 2], "bend": 3 }), json!({ "type": "text", "at": [1, 1], "text": "a", "frame": "callout" }), json!({ "type": "text", "at": [1, 1], "text": "a", "frame": "cloud" }), json!({ "type": "text", "at": [1, 2] }), json!({ "type": "spiral" }), json!({ "type": "box", "rect": [1, 2, 3, 4], "color": "teal" })] {
            assert!(parse_mark(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_marked_screenshot_goes_next_to_the_picture() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("Снимок.png");
        std::fs::write(&src, picture::encode_png(200, 100, &[240u8; 200 * 100 * 4]).unwrap()).unwrap();
        let out = mark(&json!({ "path": src.to_str().unwrap(), "marks": [
            { "type": "arrow", "from": [10, 10], "to": [150, 80] },
            { "type": "step", "at": [30, 60] },
            { "type": "text", "at": [100, 10], "text": "Тут" },
        ] }))
        .unwrap();
        assert!(out[0]["text"].as_str().unwrap().contains("Снимок (пометки).png`"), "{out:?}");
        assert_eq!(out[1]["mimeType"], "image/png");
        assert_eq!(picture::png_size(&dir.join("Снимок (пометки).png")).unwrap(), (200, 100));
        assert_eq!(picture::marked_path(&src), dir.join("Снимок (пометки 2).png"), "the next one never overwrites");
        // An arrow from above the picture: the canvas grows to hold it.
        let out = mark(&json!({ "path": src.to_str().unwrap(), "marks": [
            { "type": "arrow", "from": [100, -120], "to": [100, 50], "head": "open", "bend": 0.2 },
            { "type": "text", "at": [20, -110], "text": "Сюда", "frame": "callout", "tip": [60, -60] },
            { "type": "spotlight", "rect": [60, 20, 80, 50] },
        ] }))
        .unwrap();
        assert!(out[0]["text"].as_str().unwrap().contains("(пометки 2).png"), "{out:?}");
        let (w, h) = picture::png_size(&dir.join("Снимок (пометки 2).png")).unwrap();
        assert!(w == 200 && h > 230, "{w}×{h}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The regression of review 707: `mark_screenshot` without a file let
    /// NovaOS save the screenshot first, so a blur mark left the picture
    /// under it readable in the screenshots folder.
    #[test]
    fn a_new_screenshot_marked_with_a_blur_reaches_the_disk_only_marked() {
        let folder = std::env::temp_dir().join(format!("nova-mcp-mark-blur-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let fake = fake::screen("mark-blur", Some(folder.clone()));
        let out = mark(&json!({ "marks": [{ "type": "blur", "rect": [0, 0, 200, 200] }], "max_size": 400 })).unwrap();
        assert!(matches!(fake.seen().as_slice(), [Request::SettingsModel { .. }, Request::Screenshot { save: false, path: None, max_size: None, .. }]), "{:?}", fake.seen());
        let files = fake::files_in(&folder);
        assert_eq!(files.len(), 1, "the marked picture alone, no raw one or temporary file beside it: {files:?}");
        let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("Снимок экрана ") && name.ends_with(" (пометки).png"), "{name}");
        assert!(out[0]["text"].as_str().unwrap().contains(&name), "{out:?}");
        let (w, h, file) = nova_image::decode(&std::fs::read(&files[0]).unwrap(), 120_000_000).unwrap();
        assert_eq!((w, h), fake::SCREEN, "the whole picture's size");
        let px = |x: u32, y: u32| &file[((y * w + x) * 4) as usize..][..4];
        for (x, y) in [(0, 0), (64, 64), (198, 198)] {
            assert_eq!(px(x, y), px(x + 1, y), "pixelated at {x},{y}: no raw neighbour survives");
        }
        assert_ne!(px(600, 300), px(601, 300), "the rest is the picture as taken");
        let shown = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, out[1]["data"].as_str().unwrap()).unwrap();
        let (sw, sh, _) = nova_image::decode(&shown, 120_000_000).unwrap();
        assert_eq!((sw, sh), (400, 200), "the reply at max_size");
        drop(fake);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Without a blur mark a new screenshot is saved by NovaOS first and
    /// marked beside it, as before; this fake refuses to save, so the
    /// request it got shows the way taken.
    #[test]
    fn a_new_screenshot_without_a_blur_is_saved_by_novaos_as_before() {
        let fake = fake::screen("mark-plain", Some(std::env::temp_dir()));
        assert!(mark(&json!({ "marks": [{ "type": "box", "rect": [4, 4, 20, 10] }] })).is_err());
        assert!(matches!(fake.seen().as_slice(), [Request::Screenshot { save: true, max_size: Some(400), .. }]), "{:?}", fake.seen());
    }

    #[test]
    fn a_new_screenshot_that_cannot_be_kept_leaves_nothing_on_the_disk() {
        let root = std::env::temp_dir().join(format!("nova-mcp-mark-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The folder NovaOS tells is a file: nothing can be written there.
        let folder = root.join("not-a-folder");
        std::fs::write(&folder, b"x").unwrap();
        let fake = fake::screen("mark-fail", Some(folder.clone()));
        assert!(mark(&json!({ "marks": [{ "type": "blur", "rect": [0, 0, 200, 200] }] })).is_err());
        assert!(fake.seen().iter().any(|r| matches!(r, Request::Screenshot { save: false, .. })), "the picture was taken, in memory");
        assert_eq!(fake::files_in(&root), vec![folder], "nothing beside: no raw, no temporary file");
        drop(fake);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn arguments_are_checked_before_asking_novaos() {
        for (tool, args) in [
            ("screenshot", json!({ "max_size": 50 })),
            ("screenshot", json!({ "window": "x" })),
            ("screenshot", json!({ "area": { "x": 0, "y": 0 } })),
            ("pick_screenshot", json!({ "mode": "everything" })),
            ("mark_screenshot", json!({ "marks": [] })),
            ("open_markup", json!({ "path": "/nonexistent.png" })),
            ("copy_screenshot", json!({})),
        ] {
            let r = call(tool, &args).unwrap();
            let err = r.unwrap_err();
            assert!(!err.starts_with("NovaOS"), "{tool} {args}: refused here, not by the compositor: {err}");
        }
        assert!(call("windows", &json!({})).is_none());
    }
}
