// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `player.html`: a recording in any browser, with nothing to install and
//! nothing loaded from the network. The page carries the frame list and
//! the markers as JSON and draws the frames from the frames folder onto a
//! canvas — a key frame, then the changed parts over it — so it plays,
//! pauses and jumps anywhere (`player.html#t=12.3`). Markers (steps,
//! notes, gestures) sit on the timeline and in a list under it.

use crate::index::Entry;
use serde::Serialize;
use serde_json::json;

const TEMPLATE: &str = include_str!("player.html");

/// A moment worth finding in the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Marker {
    /// Milliseconds from the start of the recording.
    pub t: u64,
    /// `step`, `action`, or a note's kind (`bug`, `hesitation`…); the
    /// player colours and names them.
    pub kind: String,
    pub label: String,
}

/// What the page shows.
pub struct Player<'a> {
    pub title: &'a str,
    /// The picture's size (the first key frame's).
    pub width: u32,
    pub height: u32,
    /// The end of the recording, ms from its start.
    pub end_ms: u64,
    /// The frames folder relative to the page, ending in `/` (or empty
    /// when the page is in it).
    pub base: &'a str,
    pub frames: &'a [Entry],
    pub markers: &'a [Marker],
}

/// The page of `p`.
pub fn html(p: &Player<'_>) -> String {
    let frames: Vec<_> = p.frames.iter().map(|e| json!([e.t, e.file, e.x, e.y, e.w, e.h, e.key as u8])).collect();
    let data = json!({ "title": p.title, "w": p.width, "h": p.height, "end": p.end_ms, "base": p.base, "frames": frames, "markers": p.markers });
    // Inside <script>: no `</script>` (nor `<!--`) may appear in the JSON.
    let data = data.to_string().replace('<', "\\u003c");
    fill(TEMPLATE, &[("__TITLE__", &escape(p.title)), ("__DATA__", &data)])
}

/// `template` with each placeholder put in, in one pass over the template:
/// what was put in is never searched again, so a title saying `__DATA__`
/// stays a title.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + values.iter().map(|(_, v)| v.len()).sum::<usize>());
    let mut rest = template;
    while let Some((at, key, value)) = values.iter().filter_map(|(k, v)| rest.find(k).map(|at| (at, k, v))).min_by_key(|(at, ..)| *at) {
        out.push_str(&rest[..at]);
        out.push_str(value);
        rest = &rest[at + key.len()..];
    }
    out.push_str(rest);
    out
}

/// Text as HTML shows it literally.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_carries_frames_and_markers_safely() {
        let frames = [Entry { t: 0, file: Entry::file_name(0), x: 0, y: 0, w: 1280, h: 720, key: true }, Entry { t: 250, file: Entry::file_name(250), x: 10, y: 20, w: 30, h: 40, key: false }];
        let markers = [Marker { t: 120, kind: "step".into(), label: "Открыть </script><b>корзину</b>".into() }];
        let page = html(&Player { title: "Тест <магазина>", width: 1280, height: 720, end_ms: 9000, base: "video/", frames: &frames, markers: &markers });
        assert!(page.starts_with("<!doctype html>"));
        assert!(page.contains("<title>Тест &lt;магазина&gt;</title>"));
        assert_eq!(page.matches("</script>").count(), 2, "the label cannot close the data's script");
        let start = page.find("id=\"rec\">").unwrap() + "id=\"rec\">".len();
        let json = &page[start..start + page[start..].find("</script>").unwrap()];
        let back: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(back["frames"][1], json!([250, "frame-0000250.png", 10, 20, 30, 40, 0]));
        assert_eq!(back["markers"][0]["label"], "Открыть </script><b>корзину</b>");
        assert_eq!((back["w"].as_u64(), back["end"].as_u64(), back["base"].as_str()), (Some(1280), Some(9000), Some("video/")));
        assert!(!page.contains("http://") && !page.contains("https://"), "nothing from the network");
    }

    #[test]
    fn placeholders_in_the_text_stay_text() {
        let markers = [Marker { t: 0, kind: "step".into(), label: "__TITLE__ и __DATA__".into() }];
        let page = html(&Player { title: "Цель __DATA__ __TITLE__", width: 10, height: 10, end_ms: 1, base: "", frames: &[], markers: &markers });
        assert!(page.contains("<title>Цель __DATA__ __TITLE__</title>"), "the title is itself");
        let start = page.find("id=\"rec\">").unwrap() + "id=\"rec\">".len();
        let json = &page[start..start + page[start..].find("</script>").unwrap()];
        let back: serde_json::Value = serde_json::from_str(json).expect("the data is where it belongs");
        assert_eq!((back["title"].as_str(), back["markers"][0]["label"].as_str()), (Some("Цель __DATA__ __TITLE__"), Some("__TITLE__ и __DATA__")));
        assert_eq!(fill("a{x}b{y}c{x}", &[("{x}", "{y}"), ("{y}", "Y")]), "a{y}bYc{y}");
    }
}
