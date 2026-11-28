// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the hands land: a point of a screenshot the agent saw, or words
//! on the screen, made a point of the desktop — so the agent never works
//! out a scale, a window's place or its shadow by hand.
//!
//! Every `screenshot` is remembered as a numbered [`Shot`]: the part of the
//! desktop its picture shows (the compositor says it,
//! [`nova_ipc::Screenshot::area`]) and, for a window, its frame then. A click
//! with `shot: N` takes x, y in that picture's pixels; the window's frame is
//! looked at again first: moved, the point goes with it; resized, its
//! content moved inside, and the click is refused rather than sent astray.
//! A click with `text` reads the screen (or a window) and clicks the words.

use crate::host::{connect, nova};
use nova_ipc::{Frame, WindowInfo};
use serde_json::{json, Value};
use std::{collections::VecDeque, sync::Mutex};

/// Screenshots remembered for `shot:`; the oldest go first.
const KEPT: usize = 32;

/// A screenshot the agent was shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub n: u64,
    /// The desktop part the picture shows, logical pixels.
    pub area: Frame,
    /// The picture's size, pixels.
    pub size: (u32, u32),
    /// A window's id and its frame when it was taken.
    pub window: Option<(u64, Frame)>,
}

impl Shot {
    /// Desktop pixels per picture pixel, across and down.
    fn scale(&self) -> (f64, f64) {
        (self.area.w as f64 / self.size.0.max(1) as f64, self.area.h as f64 / self.size.1.max(1) as f64)
    }

    /// The desktop point of picture point (`px`, `py`), the window's frame
    /// being `now` (`None`: it is gone).
    pub fn point(&self, px: f64, py: f64, now: Option<Option<Frame>>) -> Result<(f64, f64), String> {
        if px < 0.0 || py < 0.0 || px > self.size.0 as f64 || py > self.size.1 as f64 {
            return Err(format!("{px},{py} is outside screenshot {} ({}×{} pixels)", self.n, self.size.0, self.size.1));
        }
        let (kx, ky) = self.scale();
        let (mut x, mut y) = (self.area.x as f64 + px * kx, self.area.y as f64 + py * ky);
        if let (Some((id, then)), Some(now)) = (self.window, now) {
            let now = now.ok_or(format!("window {id} of screenshot {} is gone", self.n))?;
            if (now.w - then.w).abs() > 0.5 || (now.h - then.h).abs() > 0.5 {
                return Err(format!(
                    "window {id} changed size since screenshot {} ({}×{} → {}×{}): what was there moved; take a new screenshot",
                    self.n, then.w, then.h, now.w, now.h
                ));
            }
            x += (now.x - then.x) as f64;
            y += (now.y - then.y) as f64;
        }
        Ok((x, y))
    }

    /// How a picture point becomes a desktop one, for the agent to read.
    pub fn told(&self) -> String {
        let (kx, ky) = self.scale();
        format!(
            "Screenshot {n}: the picture shows desktop {x},{y} {w}×{h}; desktop x = {x} + picture x × {kx:.4}, y = {y} + picture y × {ky:.4}. \
             click, pointer_move and scroll take shot: {n} with x, y in this picture's pixels and do this themselves.",
            n = self.n,
            x = round(self.area.x as f64),
            y = round(self.area.y as f64),
            w = round(self.area.w as f64),
            h = round(self.area.h as f64),
        )
    }
}

fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

static SHOTS: Mutex<(u64, VecDeque<Shot>)> = Mutex::new((0, VecDeque::new()));

/// Remember a screenshot of `area` at `size` (of `window`, with its frame
/// then): its number for `shot:`.
pub fn remember(area: Frame, size: (u32, u32), window: Option<(u64, Frame)>) -> Shot {
    let mut kept = SHOTS.lock().unwrap_or_else(|e| e.into_inner());
    kept.0 += 1;
    let shot = Shot { n: kept.0, area, size, window };
    if kept.1.len() == KEPT {
        kept.1.pop_front();
    }
    kept.1.push_back(shot.clone());
    shot
}

fn recall(n: u64) -> Result<Shot, String> {
    let kept = SHOTS.lock().unwrap_or_else(|e| e.into_inner());
    kept.1.iter().find(|s| s.n == n).cloned().ok_or(format!("no screenshot {n} is remembered (the last {KEPT} are): take one"))
}

/// A window's frame now, from the compositor.
pub fn frame_of(window: u64) -> Result<Option<Frame>, String> {
    Ok(windows()?.into_iter().find(|w| w.id == window).map(|w| w.frame))
}

/// Raise the pictured window and obtain the desktop frame the compositor
/// actually laid out for input. A video can keep redrawing inside that frame.
fn to_front(id: u64) -> Result<Frame, String> {
    let mut c = connect()?;
    let w = c.windows().map_err(nova)?.into_iter().find(|w| w.id == id).ok_or(format!("there is no window {id}: see windows"))?;
    if !w.focused {
        c.act(&nova_ipc::Request::Focus { id }).map_err(nova)?;
    }
    // Only a genuinely pending configure or placement can consume this
    // deadline. A normal focus change returns with the first ready frame.
    c.wait_window_ready(id, !w.focused, nova_ipc::DEFAULT_SETTLE_TIMEOUT_MS).map_err(nova)
}

fn windows() -> Result<Vec<WindowInfo>, String> {
    connect()?.windows().map_err(nova)
}

/// `args` of a hands tool with its points made desktop points: from
/// `shot` (picture pixels) or from `text` (words on the screen). Says how
/// it aimed, for the reply; `None` when the call gave desktop points.
pub fn resolve(name: &str, args: &Value) -> Result<(Value, Option<String>), String> {
    let mut args = args.clone();
    if let Some(words) = args["text"].as_str().filter(|_| name == "click" || name == "pointer_move").map(str::to_string) {
        if args["x"].is_number() || args["shot"].is_number() {
            return Err("aim by text, or by x and y, not both".into());
        }
        let window = args["window"].as_u64();
        if let Some(id) = window {
            to_front(id)?;
        }
        let found = find_text(&words, window, args["nth"].as_u64())?;
        args["x"] = json!(found.0);
        args["y"] = json!(found.1);
        args["target_w"] = json!(found.2);
        args["target_h"] = json!(found.3);
        return Ok((args, Some(format!("«{words}» found at {},{}", round(found.0), round(found.1)))));
    }
    let Some(n) = args["shot"].as_u64() else { return Ok((args, None)) };
    let shot = recall(n)?;
    // A window's picture shows all of it, even where another window lies
    // over it on the screen: the click would land on that one. It comes to
    // the front first (seen live 16.11: a click on a covered terminal's
    // picture went to the terminal above).
    let now = shot.window.map(|(id, _)| to_front(id).map(Some)).transpose()?;
    let pairs: &[(&str, &str)] = if name == "drag" { &[("from_x", "from_y"), ("to_x", "to_y")] } else { &[("x", "y")] };
    let mut said = Vec::new();
    for (kx, ky) in pairs {
        let (px, py) = (args[*kx].as_f64().ok_or(format!("{kx} must be a number"))?, args[*ky].as_f64().ok_or(format!("{ky} must be a number"))?);
        let (x, y) = shot.point(px, py, now)?;
        args[*kx] = json!(x);
        args[*ky] = json!(y);
        said.push(format!("{px},{py} of screenshot {n} is {},{} on the desktop", round(x), round(y)));
    }
    Ok((args, Some(said.join("; "))))
}

/// The `area` of a call ({x, y, w, h}) as a part of the desktop: desktop
/// pixels, or with `shot` that screenshot's picture pixels, made desktop
/// ones as a click's are (a window moved since is followed). `None`: none given.
pub fn area(args: &Value) -> Result<Option<Frame>, String> {
    let a = &args["area"];
    if a.is_null() {
        return Ok(None);
    }
    let n = |k: &str| a[k].as_f64().ok_or(format!("area needs x, y, w and h as numbers ({k} is missing)"));
    let (x, y, w, h) = (n("x")?, n("y")?, n("w")?, n("h")?);
    if w <= 0.0 || h <= 0.0 {
        return Err("area needs a width and a height".into());
    }
    let ((x0, y0), (x1, y1)) = match args["shot"].as_u64() {
        None => ((x, y), (x + w, y + h)),
        Some(k) => {
            let shot = recall(k)?;
            let now = shot.window.map(|(id, _)| frame_of(id)).transpose()?;
            (shot.point(x, y, now)?, shot.point(x + w, y + h, now)?)
        }
    };
    Ok(Some(Frame { x: x0 as f32, y: y0 as f32, w: (x1 - x0) as f32, h: (y1 - y0) as f32 }))
}

/// Read the screen (or `window`) and find `words`: the centre of the
/// match and its size, desktop pixels. Several equally good: the `nth`
/// (from 1), else they are listed for the agent to choose.
fn find_text(words: &str, window: Option<u64>, nth: Option<u64>) -> Result<(f64, f64, f64, f64), String> {
    let area = match window {
        Some(id) => {
            let w = windows()?.into_iter().find(|w| w.id == id).ok_or(format!("there is no window {id}: see windows"))?;
            Some(w.content.unwrap_or(w.frame))
        }
        None => None,
    };
    let page = super::reading::read_desktop(area)?;
    let found = matches(&page, words);
    let pick = match (found.len(), nth) {
        (0, _) => {
            let place = window.map_or(String::new(), |id| format!(" in window {id}"));
            return Err(format!("«{words}» is not on the screen{place} (read by OCR): read_text shows what is"));
        }
        (_, Some(k)) => found.get(k.saturating_sub(1) as usize).ok_or(format!("only {} place(s) say «{words}»", found.len()))?,
        (1, None) => &found[0],
        (_, None) => {
            let at = |m: &Found| format!("{},{}", round(m.rect.0 + m.rect.2 / 2.0), round(m.rect.1 + m.rect.3 / 2.0));
            let list: Vec<String> = found.iter().enumerate().map(|(i, m)| format!("{}: «{}» at {}", i + 1, m.text, at(m))).collect();
            return Err(format!("«{words}» is in {} places; give nth (or a window): {}", found.len(), list.join("; ")));
        }
    };
    let (x, y, w, h) = pick.rect;
    Ok((x + w / 2.0, y + h / 2.0, w, h))
}

/// Words found on a desktop page: what they say and their box (desktop).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub text: String,
    pub rect: (f64, f64, f64, f64),
}

/// Runs of words of one line that say `query` (case and punctuation
/// aside): whole matches first, then lines that contain it, top to bottom.
pub fn matches(page: &[Found], query: &str) -> Vec<Found> {
    let norm = |s: &str| {
        let kept: String = s.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().to_lowercase();
        kept.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let want = norm(query);
    if want.is_empty() {
        return Vec::new();
    }
    let n = want.split(' ').count();
    let (mut exact, mut partial) = (Vec::new(), Vec::new());
    for start in 0..page.len() {
        let run = &page[start..(start + n).min(page.len())];
        if run.len() < n || !same_line(run) {
            continue;
        }
        let said = norm(&run.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
        let rect = union(run);
        let text = run.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        if said == want {
            exact.push(Found { text, rect });
        } else if said.contains(&want) {
            partial.push(Found { text, rect });
        }
    }
    if exact.is_empty() { partial } else { exact }
}

/// Words of one line: their boxes overlap in height.
fn same_line(run: &[Found]) -> bool {
    run.windows(2).all(|p| {
        let (a, b) = (p[0].rect, p[1].rect);
        a.1 < b.1 + b.3 && b.1 < a.1 + a.3 && b.0 >= a.0
    })
}

fn union(run: &[Found]) -> (f64, f64, f64, f64) {
    let x0 = run.iter().map(|w| w.rect.0).fold(f64::MAX, f64::min);
    let y0 = run.iter().map(|w| w.rect.1).fold(f64::MAX, f64::min);
    let x1 = run.iter().map(|w| w.rect.0 + w.rect.2).fold(f64::MIN, f64::max);
    let y1 = run.iter().map(|w| w.rect.1 + w.rect.3).fold(f64::MIN, f64::max);
    (x0, y0, x1 - x0, y1 - y0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f32, y: f32, w: f32, h: f32) -> Frame {
        Frame { x, y, w, h }
    }

    #[test]
    fn a_picture_point_becomes_a_desktop_point() {
        // A 4K monitor at 1.75 shown 1280 wide: the picture is 2194×1234 logical.
        let shot = Shot { n: 1, area: frame(0.0, 0.0, 2194.0, 1234.0), size: (1280, 720), window: None };
        let (x, y) = shot.point(640.0, 360.0, None).unwrap();
        assert!((x - 1097.0).abs() < 0.01 && (y - 617.0).abs() < 0.01, "{x},{y}");
        assert!(shot.point(1300.0, 10.0, None).is_err(), "outside the picture");
        assert!(shot.told().contains("shot: 1"));
    }

    #[test]
    fn a_window_that_moved_takes_the_point_along_and_one_resized_is_refused() {
        let then = frame(100.0, 50.0, 1302.0, 707.0);
        let shot = Shot { n: 2, area: frame(100.0, 94.0, 1302.0, 663.0), size: (1302, 663), window: Some((7, then)) };
        assert_eq!(shot.point(10.0, 10.0, Some(Some(then))).unwrap(), (110.0, 104.0));
        assert_eq!(shot.point(10.0, 10.0, Some(Some(frame(300.0, 60.0, 1302.0, 707.0)))).unwrap(), (310.0, 114.0), "moved with it");
        let err = shot.point(10.0, 10.0, Some(Some(frame(0.0, 0.0, 1757.0, 990.0)))).unwrap_err();
        assert!(err.contains("1302×707 → 1757×990") && err.contains("new screenshot"), "{err}");
        assert!(shot.point(10.0, 10.0, Some(None)).unwrap_err().contains("gone"));
    }

    #[test]
    fn screenshots_are_remembered_by_number() {
        let a = remember(frame(0.0, 0.0, 10.0, 10.0), (10, 10), None);
        let b = remember(frame(5.0, 5.0, 10.0, 10.0), (20, 20), None);
        assert!(b.n > a.n);
        assert_eq!(recall(b.n).unwrap(), b);
        let (args, said) = resolve("click", &json!({"shot": b.n, "x": 10, "y": 4})).unwrap();
        assert_eq!((args["x"].as_f64(), args["y"].as_f64()), (Some(10.0), Some(7.0)));
        assert!(said.unwrap().contains("is 10,7 on the desktop"));
        let (args, _) = resolve("drag", &json!({"shot": b.n, "from_x": 0, "from_y": 0, "to_x": 20, "to_y": 20})).unwrap();
        assert_eq!((args["from_x"].as_f64(), args["to_y"].as_f64()), (Some(5.0), Some(15.0)));
        assert!(resolve("click", &json!({"shot": 999_999, "x": 1, "y": 1})).is_err());
        let (same, said) = resolve("click", &json!({"x": 1, "y": 2})).unwrap();
        assert_eq!((same, said), (json!({"x": 1, "y": 2}), None), "desktop points stay");
    }

    /// An area to wait for, in desktop pixels or in a screenshot's.
    #[test]
    fn an_area_is_made_a_part_of_the_desktop() {
        assert_eq!(area(&json!({})).unwrap(), None);
        assert_eq!(area(&json!({"area": {"x": 10, "y": 20, "w": 300, "h": 200}})).unwrap(), Some(frame(10.0, 20.0, 300.0, 200.0)));
        let s = remember(frame(100.0, 0.0, 200.0, 100.0), (100, 50), None);
        assert_eq!(area(&json!({"shot": s.n, "area": {"x": 10, "y": 10, "w": 50, "h": 20}})).unwrap(), Some(frame(120.0, 20.0, 100.0, 40.0)));
        assert!(area(&json!({"area": {"x": 1, "y": 2, "w": 0, "h": 4}})).is_err(), "no width");
        assert!(area(&json!({"area": {"x": 1, "y": 2}})).is_err());
    }

    #[test]
    fn words_are_found_by_what_they_say() {
        let w = |t: &str, x: f64, y: f64| Found { text: t.into(), rect: (x, y, 60.0, 20.0) };
        let page = vec![w("Вакансии", 10.0, 10.0), w("Поиск", 100.0, 10.0), w("Принять", 10.0, 100.0), w("приглашение", 80.0, 100.0), w("Принять,", 10.0, 200.0)];
        let found = matches(&page, "принять");
        assert_eq!(found.len(), 2, "the comma is no difference: {found:?}");
        let found = matches(&page, "Принять приглашение");
        assert_eq!(found, vec![Found { text: "Принять приглашение".into(), rect: (10.0, 100.0, 130.0, 20.0) }]);
        assert!(matches(&page, "Поиск Принять").is_empty(), "not on one line");
        assert_eq!(matches(&page, "Поис").len(), 1, "a part of a word when nothing says it whole");
        assert!(matches(&page, "  ").is_empty());
    }
}
