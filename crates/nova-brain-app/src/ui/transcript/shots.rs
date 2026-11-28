// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pictures in the transcript as a gallery: the shots a task's tools gave
//! back while it checked its work ([`Event::Shots`]: a `screenshot`, a test
//! step's look), the pictures a run of steps read, those given with the
//! user's message and the latest shots of a subtask its update names.
//!
//! Tiles are big enough to read a screen in them without opening it
//! (about three times the old thumbnails), the picture fitted whole on a
//! quiet backdrop (a screenshot is never cropped), its caption under it —
//! what the step checked. Tiles wrap into a grid as wide as the text; a
//! gallery shows [`FOLDED_ROWS`] rows of it and «Ещё N снимков» opens the
//! rest. A click opens the picture in «Разметка» (`open_picture`), where
//! «Передать Помощнику» brings it back to this chat.
//!
//! Shots in a row — between two things the agent or the user said — are
//! one gallery, at the first of them, in the order they were taken.
//! Thumbnails come from the worker (`thumbs`), never this thread.

use crate::words::transcript as w;
use super::super::{BrainAction, B};
use super::rows::Row;
use super::steps::label;
use crate::thumbs::Thumb;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_brain::{Entry, Event, Item, Tool};
use nova_paint::{Icon, PlateStyle};
use std::collections::HashMap;

/// One picture of a gallery and what it shows.
#[derive(Debug, Clone, PartialEq, Hash)]
pub(super) struct Tile {
    pub path: String,
    pub caption: String,
}

/// A tile at its widest, and its shape (a 16:10 screen fills it): about
/// three times the old 128 × 76 thumbnails, two to the widest text column.
const TILE_W: f32 = 354.0;
const RATIO: f32 = 1.6;
/// Narrower than this, a row holds one tile fewer.
const TILE_MIN: f32 = 240.0;
/// Between tiles, across and down.
const GAP: f32 = 12.0;
/// The caption's line under a tile.
const CAPTION: f32 = 22.0;
/// Rows of tiles a folded gallery shows.
pub(super) const FOLDED_ROWS: usize = 2;
/// The line that opens or folds a gallery.
const MORE: f32 = 26.0;

/// What opens and folds the gallery that starts at entry `seq`.
pub(super) fn key(seq: u64) -> String {
    format!("shots:{seq}")
}

/// Tiles in a row `width` wide (`count` of them at most), and a tile's
/// width and picture height.
pub(super) fn grid(width: f32, count: usize) -> (usize, f32, f32) {
    let cols = (((width + GAP) / (TILE_MIN + GAP)).floor() as usize).clamp(1, 2).min(count.max(1));
    let w = ((width - GAP * (cols - 1) as f32) / cols as f32).clamp(1.0, TILE_W);
    (cols, w, (w / RATIO).round())
}

/// The rows of a gallery of `tiles` laid out `width` wide: rows of tiles
/// (`right`: against the right edge, under the user's message), then the
/// line that opens the rest when it is folded (`open`: it is not).
pub(super) fn rows(tiles: &[Tile], width: f32, key: &str, open: bool, right: bool) -> Vec<(f32, Row)> {
    let (cols, w, h) = grid(width, tiles.len());
    let shown = if open { tiles.len() } else { tiles.len().min(cols * FOLDED_ROWS) };
    let captioned = tiles.iter().any(|t| !t.caption.is_empty());
    let row_h = h + if captioned { CAPTION } else { 0.0 } + GAP;
    let mut out: Vec<(f32, Row)> = tiles[..shown].chunks(cols).map(|row| (row_h, Row::Shots { tiles: row.to_vec(), w, h, right })).collect();
    if tiles.len() > cols * FOLDED_ROWS {
        out.push((MORE, Row::ShotsMore { key: key.into(), hidden: tiles.len() - shown, open }));
    }
    out
}

/// The galleries of `entries`, by the index of the shots' entry each
/// starts at; the later shots of a gallery make no rows of their own.
pub(super) fn groups(entries: &[Entry]) -> HashMap<usize, Vec<Tile>> {
    let mut out: HashMap<usize, Vec<Tile>> = HashMap::new();
    let mut calls: HashMap<&str, (&Tool, Option<&str>)> = HashMap::new();
    let (mut step, mut lead): (Option<&str>, Option<usize>) = (None, None);
    for (i, e) in entries.iter().enumerate() {
        match &e.item {
            Item::User { .. } => (step, lead) = (None, None),
            Item::Agent { event: Event::ToolStarted { id, tool } } => {
                match tool {
                    Tool::Other { input, .. } if tool.is_mcp("test_step") => step = input["name"].as_str().filter(|s| !s.trim().is_empty()),
                    _ => {}
                }
                calls.insert(id, (tool, step));
            }
            Item::Agent { event: Event::Shots { id, shots } } => {
                let caption = calls.get(id.as_str()).map_or(String::new(), |(tool, step)| caption(tool, *step));
                let tiles = shots.iter().filter(|s| !s.path.is_empty()).map(|s| Tile { path: s.path.clone(), caption: caption.clone() });
                out.entry(*lead.get_or_insert(i)).or_default().extend(tiles);
            }
            // The agent spoke, asked or ended: the next shots are a gallery of their own.
            Item::Agent { event: Event::Text { .. } | Event::Approval(_) | Event::TurnFinished { .. } | Event::Error(_) } => lead = None,
            _ => {}
        }
    }
    out
}

/// What a shot shows: the caption the agent gave it, else the test step
/// it was taken in, else what the call did.
fn caption(tool: &Tool, step: Option<&str>) -> String {
    let given = match tool {
        Tool::Other { input, .. } => input["caption"].as_str().map(str::trim).filter(|c| !c.is_empty()),
        _ => None,
    };
    match (given, step) {
        (Some(c), _) => c.to_string(),
        (None, Some(step)) => w::shot_step(step.trim()),
        (None, None) => label(tool),
    }
}

/// `line` without the paths of pictures in it, and those paths: a
/// subtask's update names its latest shots so.
pub(super) fn pictures_in(line: &str) -> (String, Vec<String>) {
    let picture = |word: &str| {
        let p = std::path::Path::new(word);
        p.is_absolute() && nova_brain::attach::Kind::of(p) == nova_brain::attach::Kind::Image
    };
    let paths: Vec<String> = line.split_whitespace().filter(|w| picture(w)).map(String::from).collect();
    if paths.is_empty() {
        return (line.to_string(), paths);
    }
    let text: Vec<&str> = line.split_whitespace().filter(|w| !picture(w)).collect();
    (text.join(" ").trim_end_matches([',', ':', ' ']).to_string(), paths)
}

/// A row of tiles in `r`, each `w` wide with a picture `h` high.
pub(super) fn draw(b: &mut B, tiles: &[Tile], (w, h): (f32, f32), right: bool, r: RectF, m: &mut dyn Measure) {
    let row_w = tiles.len() as f32 * w + (tiles.len().saturating_sub(1)) as f32 * GAP;
    let x0 = if right { r.x + r.w - row_w } else { r.x };
    for (k, tile) in tiles.iter().enumerate() {
        let at = RectF::new(x0 + k as f32 * (w + GAP), r.y, w, h);
        picture(b, &tile.path, at);
        if !tile.caption.is_empty() {
            let st = b.ts(12.5, 400, b.text2());
            let text = m.ellipsize(&tile.caption, w, &st);
            b.line(at.x, at.y + h, CAPTION, text, st);
        }
    }
}

/// A picture fitted whole into `r` on its backdrop: a click opens it.
/// Until it is decoded the backdrop holds the picture glyph; a file that
/// is gone (the folder's bound took it) says so.
fn picture(b: &mut B, path: &str, r: RectF) {
    let backdrop = if b.dark { b.p.track.with_alpha(0.35) } else { b.p.track.with_alpha(0.55) };
    b.plate("shot-back", r, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(8.0, backdrop, backdrop) });
    match b.thumb(std::path::Path::new(path), r.w.max(r.h)) {
        Thumb::Ready(bitmap) => {
            // Fitted whole, never blown up past its own pixels.
            let k = (r.w / bitmap.width as f32).min(r.h / bitmap.height as f32).min(1.0 / b.scale());
            let (pw, ph) = (bitmap.width as f32 * k, bitmap.height as f32 * k);
            let rect = RectF::new(r.x + (r.w - pw) / 2.0, r.y + (r.h - ph) / 2.0, pw, ph);
            b.out.push(Prim::Bitmap { rect, bitmap, src: None });
            b.hit(r, BrainAction::Open(path.to_string()));
        }
        Thumb::Loading => b.icon(RectF::new(r.x + (r.w - 24.0) / 2.0, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0), Icon::Image, b.text2()),
        Thumb::Failed => {
            let st = b.ts(12.5, 500, b.text2());
            b.icon(RectF::new(r.x + (r.w - 20.0) / 2.0, r.y + r.h / 2.0 - 24.0, 20.0, 20.0), Icon::Image, b.text2());
            b.line(r.x + 12.0, r.y + r.h / 2.0, 20.0, w::shot_gone(), st);
        }
    }
}

/// «Ещё 5 снимков» under a folded gallery, «Свернуть снимки» under an open one.
pub(super) fn more(b: &mut B, key: &str, hidden: usize, open: bool, r: RectF, m: &mut dyn Measure) {
    let st = b.ts(12.5, 600, b.theme.accent.agent_from);
    let text = if open { w::shots_fold().to_string() } else { w::shots_more(&w::SHOTS.count(hidden)) };
    let tw = m.text_width(&text, &st);
    b.icon(RectF::new(r.x, r.y + (r.h - 11.0) / 2.0, 11.0, 11.0), if open { Icon::ChevronDown } else { Icon::ChevronRight }, st.color);
    b.line(r.x + 16.0, r.y, r.h, text, st);
    b.hit(RectF::new(r.x, r.y, 16.0 + tw, r.h), BrainAction::Expand(key.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::shot::Shot;
    use serde_json::json;

    fn shots(id: &str, paths: &[&str]) -> Item {
        let shots = paths.iter().map(|p| Shot { path: (*p).into(), media_type: "image/png".into(), bytes: vec![] }).collect();
        Item::Agent { event: Event::Shots { id: id.into(), shots } }
    }

    fn call(id: &str, tool: &str, input: serde_json::Value) -> Item {
        Item::Agent { event: Event::ToolStarted { id: id.into(), tool: Tool::Other { name: format!("nova · {tool}"), input } } }
    }

    fn entries(items: Vec<Item>) -> Vec<Entry> {
        items.into_iter().enumerate().map(|(i, item)| Entry { seq: i as u64 + 1, at: 0, item }).collect()
    }

    #[test]
    fn tiles_are_three_times_the_old_thumbnails_and_wrap_to_the_column() {
        assert_eq!(grid(720.0, 5), (2, 354.0, 221.0), "two to the widest column, 16:10");
        assert_eq!(grid(600.0, 5), (2, 294.0, 184.0));
        assert_eq!(grid(600.0, 1), (1, 354.0, 221.0), "one picture as big as a tile goes");
        assert_eq!(grid(400.0, 5), (1, 354.0, 221.0), "one to a narrow one, as wide as it can");
        let (_, w, _) = grid(200.0, 5);
        assert_eq!(w, 200.0, "never wider than the column");
        let tiles: Vec<Tile> = (0..7).map(|k| Tile { path: format!("/s/{k}.png"), caption: "шаг".into() }).collect();
        let folded = rows(&tiles, 720.0, "shots:3", false, false);
        let kinds: Vec<usize> = folded.iter().map(|(_, r)| if let Row::Shots { tiles, .. } = r { tiles.len() } else { 0 }).collect();
        assert_eq!(kinds, [2, 2, 0], "two rows, then «ещё»");
        assert!(matches!(&folded[2].1, Row::ShotsMore { hidden: 3, open: false, .. }));
        assert_eq!(folded[0].0, 221.0 + CAPTION + GAP);
        let open = rows(&tiles, 720.0, "shots:3", true, false);
        assert_eq!(open.len(), 5, "four rows of all seven, then «свернуть»");
        assert_eq!(rows(&tiles[..2], 720.0, "k", false, false).len(), 1, "nothing to open");
    }

    #[test]
    fn shots_in_a_row_are_one_gallery_with_what_each_checked() {
        let items = entries(vec![
            Item::user("проверь"),
            call("t1", "test_step", json!({"name": "Открыть окно"})),
            call("s1", "screenshot", json!({})),
            shots("s1", &["/a/s1-1.png"]),
            call("s2", "screenshot", json!({"caption": "Кнопка на месте"})),
            shots("s2", &["/a/s2-1.png", ""]),
            Item::Agent { event: Event::Text { id: "x".into(), delta: "Готово.".into() } },
            call("s3", "screenshot", json!({})),
            shots("s3", &["/a/s3-1.png"]),
        ]);
        let g = groups(&items);
        let first: Vec<(&str, &str)> = g[&3].iter().map(|t| (t.path.as_str(), t.caption.as_str())).collect();
        assert_eq!(first, [("/a/s1-1.png", "Шаг: Открыть окно"), ("/a/s2-1.png", "Кнопка на месте")], "a file not written is left out");
        assert!(!g.contains_key(&5), "the second shot is in the first gallery");
        assert_eq!(g[&8].len(), 1, "after the answer, a gallery of its own");
        assert!(!g[&8][0].caption.is_empty(), "what the call did, without a caption or a step");
    }

    #[test]
    fn a_subtasks_line_gives_its_pictures_apart() {
        let (text, paths) = pictures_in("Задача 5 «тесты»: закончила, снимки: 2 /s/5/shots/a.png /s/5/shots/b.png");
        assert_eq!(text, "Задача 5 «тесты»: закончила, снимки: 2");
        assert_eq!(paths, ["/s/5/shots/a.png", "/s/5/shots/b.png"]);
        assert_eq!(pictures_in("Задача 2: работает").1.len(), 0);
    }
}
