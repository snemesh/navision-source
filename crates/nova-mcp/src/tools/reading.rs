// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text on the screen for agents: `read_text` reads a screenshot (or the
//! screen, an area of it) by OCR, as ⇧⊞2 does for the user, and gives the
//! text and every word with its box — on the desktop, in the coordinates
//! the hands click at, when it read the screen.

use super::{text, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{Frame, Request};
use serde_json::{json, Value};

pub struct Reading;

impl ToolSet for Reading {
    fn tools(&self) -> Vec<Value> {
        vec![json!({
            "name": "read_text",
            "description": "Read the text on the NovaOS screen, an area of it or a screenshot (OCR, Russian and English), as ⇧⊞2 does for the user. You get the text line by line and each word with its box: reading the screen or an area, boxes are in desktop logical pixels — the coordinates click and pointer_move take, so you can click a word you found; reading a file, in its pixels. Faster and more exact than looking at a picture for text. With copy, the text also goes to the user's clipboard.",
            "inputSchema": { "type": "object", "required": [], "properties": {
                "area": { "type": "object", "description": "Only this part of the desktop, in logical pixels", "required": ["x", "y", "width", "height"], "properties": {
                    "x": { "type": "number" }, "y": { "type": "number" }, "width": { "type": "number" }, "height": { "type": "number" } } },
                "window": { "type": "integer", "description": "Only this window's part of the screen (id from windows; it must be in front)" },
                "path": { "type": "string", "description": "A PNG to read instead of the screen (absolute or ~/…)" },
                "words": { "type": "boolean", "description": "Give each word with its box (default true)" },
                "copy": { "type": "boolean", "description": "Also put the text on the user's clipboard" },
            } },
        })]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        (name == "read_text").then(|| read(args))
    }
}

/// Where the read picture is on the desktop: its top left and desktop
/// pixels per picture pixel; none for a file.
type Place = Option<(f64, f64, f64)>;

fn read(args: &Value) -> Result<Vec<Value>, String> {
    let words = args["words"].as_bool().unwrap_or(true);
    let window_area;
    let area = match args["window"].as_u64() {
        Some(id) if args["area"].is_null() => {
            let w = connect()?.windows().map_err(nova)?.into_iter().find(|w| w.id == id).ok_or(format!("there is no window {id}: see windows"))?;
            let f = w.content.unwrap_or(w.frame);
            window_area = json!({ "x": f.x, "y": f.y, "width": f.w, "height": f.h });
            &window_area
        }
        Some(_) => return Err("read a window or an area, not both".into()),
        None => &args["area"],
    };
    let (page, place) = match (&args["path"], area) {
        (Value::String(p), Value::Null) => {
            let path = std::fs::canonicalize(nova_paths::xdg::expand_tilde(p)).map_err(|e| format!("{p}: {e}"))?;
            (nova_ocr::read_png(&path).map_err(|e| e.to_string())?, None)
        }
        (Value::Null, area) => screen(area)?,
        _ => return Err("read the screen (with area or without) or a path, not both".into()),
    };
    let text_read = page.text();
    if args["copy"].as_bool().unwrap_or(false) && !text_read.is_empty() {
        connect()?.act(&Request::CopyText { text: text_read.clone() }).map_err(nova)?;
    }
    let said = if text_read.is_empty() { "No text there.".to_string() } else { format!("{} line(s) of text:\n\n{text_read}", page.lines()) };
    let mut out = vec![text(said)];
    if words && !page.is_empty() {
        let list: Vec<Value> = page.words.iter().map(|w| word(w, place)).collect();
        out.push(text(serde_json::to_string(&json!({ "coordinates": if place.is_some() { "desktop" } else { "picture" }, "words": list })).unwrap_or_default()));
    }
    Ok(out)
}

/// A word and its box (x, y, width, height), on the desktop when `place` says where.
fn word(w: &nova_ocr::Word, place: Place) -> Value {
    let (x, y, ww, h) = w.rect;
    let (ox, oy, k) = place.unwrap_or((0.0, 0.0, 1.0));
    let at = |v: f32, o: f64| ((o + v as f64 * k) * 10.0).round() / 10.0;
    json!({ "text": w.text, "box": [at(x, ox), at(y, oy), ((ww as f64 * k) * 10.0).round() / 10.0, ((h as f64 * k) * 10.0).round() / 10.0], "line": [w.line.0, w.line.1, w.line.2] })
}

/// The active monitor, or `area` of the desktop, read at its full size.
fn screen(area: &Value) -> Result<(nova_ocr::Page, Place), String> {
    let region = match area {
        Value::Null => None,
        a => {
            let n = |k: &str| a[k].as_f64().map(|v| v as f32).ok_or(format!("area.{k} must be a number"));
            Some(Frame { x: n("x")?, y: n("y")?, w: n("width")?, h: n("height")? })
        }
    };
    let mut c = connect()?;
    let shot = c.screenshot(&shot_request(region)).map_err(nova)?;
    // The part of the desktop the picture shows, as the compositor says
    // (a region cut to its monitor); an older one says nothing of it.
    let origin = match (shot.area, region) {
        (Some(f), _) | (None, Some(f)) => (f.x as f64, f.y as f64, f.w as f64),
        (None, None) => {
            let o = c.outputs().map_err(nova)?.into_iter().find(|o| o.active).ok_or("no monitor is active")?;
            (o.x as f64, o.y as f64, o.width as f64)
        }
    };
    let png = shot.png_bytes().ok_or("NovaOS sent no image")??;
    let (page, width) = (nova_ocr::read_png_bytes(&png).map_err(|e| e.to_string())?, shot.width);
    // Desktop pixels per picture pixel: the logical width over the picture's.
    let k = if width > 0 { origin.2 / width as f64 } else { 1.0 };
    Ok((page, Some((origin.0, origin.1, k))))
}

/// The words of the active monitor, or `area` of the desktop, with their
/// boxes on the desktop ([`super::aim`] clicks them).
pub(crate) fn read_desktop(area: Option<Frame>) -> Result<Vec<super::aim::Found>, String> {
    let area = area.map_or(Value::Null, |f| json!({ "x": f.x, "y": f.y, "width": f.w, "height": f.h }));
    let (page, place) = screen(&area)?;
    let (ox, oy, k) = place.unwrap_or((0.0, 0.0, 1.0));
    Ok(page
        .words
        .iter()
        .map(|w| {
            let (x, y, ww, h) = w.rect;
            super::aim::Found { text: w.text.clone(), rect: (ox + x as f64 * k, oy + y as f64 * k, ww as f64 * k, h as f64 * k) }
        })
        .collect())
}

/// The picture to read: at its full size, so small text stays readable,
/// and back in the reply, not through a file. An agent's cage puts a tmpfs
/// of its own over XDG_RUNTIME_DIR, so a file the compositor writes there
/// is not one `nova-mcp` can see (#812).
fn shot_request(region: Option<Frame>) -> Request {
    Request::Screenshot { window: None, frame: false, region, output: None, path: None, cursor: false, max_size: None, save: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_land_on_the_desktop_where_the_picture_was() {
        let w = nova_ocr::Word { text: "Сохранить".into(), rect: (200.0, 100.0, 80.0, 20.0), confidence: 95.0, line: (1, 1, 1) };
        // A 2× monitor at x 1920: picture pixels are half a desktop pixel.
        assert_eq!(word(&w, Some((1920.0, 0.0, 0.5)))["box"], json!([2020.0, 50.0, 40.0, 10.0]));
        assert_eq!(word(&w, None)["box"], json!([200.0, 100.0, 80.0, 20.0]));
    }

    #[test]
    fn arguments_are_checked_before_asking_novaos() {
        let r = read(&json!({ "path": "/x.png", "area": { "x": 0, "y": 0, "width": 1, "height": 1 } }));
        assert!(r.is_err_and(|e| e.contains("not both")));
        assert!(read(&json!({ "path": "/nonexistent-nova.png" })).is_err());
        assert!(read(&json!({ "area": { "x": 0 } })).is_err_and(|e| e.contains("area.")));
        assert!(Reading.call("screenshot", &json!({})).is_none());
    }

    #[test]
    fn the_screen_comes_back_in_the_reply_at_full_size_not_through_a_file() {
        let region = Some(Frame { x: 10.0, y: 20.0, w: 300.0, h: 40.0 });
        let Request::Screenshot { path, max_size, region: asked, save, .. } = shot_request(region) else { panic!("a screenshot") };
        assert_eq!(path, None, "a file the compositor writes is out of the agent cage's sight (#812)");
        assert_eq!((max_size, save), (None, false), "full size, kept nowhere");
        assert_eq!(asked, region);
    }
}
