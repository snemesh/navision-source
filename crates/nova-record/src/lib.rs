// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screen recordings of NovaOS, on the side of the client that asked for
//! one. The compositor only captures changed frames and writes them —
//! `frame-<ms>.png` and `frames.jsonl` ([`index`]) in a folder, off its
//! main thread; turning them into something to watch is done here, in the
//! client's process, once the recording has stopped: an animated PNG
//! ([`apng`], the frames' compressed data copied, nothing decoded) and a
//! self-contained `player.html` ([`player`]) with markers.
//!
//! [`build`] does both for a frames folder; [`digest`] tells it for a
//! model: a few whole pictures and a timeline of what happened. A video
//! of the recording is `nova-recd`'s, spoken to as [`video`] says.

pub mod apng;
pub mod digest;
pub mod index;
pub mod player;
pub mod video;

pub use apng::Assembled;
pub use index::Entry;
pub use player::Marker;

use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The page that plays a recording.
pub const PLAYER: &str = "player.html";
/// The animated PNG of a recording.
pub const APNG: &str = "session.apng";
/// An APNG larger than this is not made; the player still plays the frames.
pub const APNG_LIMIT: u64 = 200 * 1024 * 1024;

/// What to build from a frames folder.
pub struct Options {
    /// The player's title.
    pub title: String,
    pub markers: Vec<Marker>,
    /// No APNG when the frames add up to more bytes than this (0: none at all).
    pub apng_limit: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self { title: "Запись экрана".into(), markers: Vec::new(), apng_limit: APNG_LIMIT }
    }
}

/// What [`build`] made.
#[derive(Debug)]
pub struct Built {
    pub player: PathBuf,
    /// The APNG and its size, or why there is none.
    pub apng: Result<(PathBuf, u64), String>,
    pub frames: usize,
    /// The recording's length, ms.
    pub end_ms: u64,
}

/// The part of `recording.json` a player needs.
#[derive(Deserialize)]
struct Summary {
    #[serde(default)]
    duration_ms: u64,
}

/// `player.html` and `session.apng` in `out` for the frames in `frames`
/// (the same folder, or one inside it, for the player's links to stay
/// relative).
pub fn build(frames: &Path, out: &Path, opts: &Options) -> Result<Built, String> {
    let entries = index::read(frames).map_err(|e| format!("{}: {e}", frames.join(index::INDEX).display()))?;
    let summary: Option<Summary> = std::fs::read(frames.join(index::SUMMARY)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let last = entries.last().map_or(0, |e| e.t);
    let end_ms = summary.map_or(0, |s| s.duration_ms).max(last);
    let (width, height) = entries.first().map_or((0, 0), |e| (e.w, e.h));
    let base = base(frames, out);
    let page = player::html(&player::Player { title: &opts.title, width, height, end_ms, base: &base, frames: &entries, markers: &opts.markers });
    let player = out.join(PLAYER);
    std::fs::write(&player, page).map_err(|e| format!("{}: {e}", player.display()))?;
    let path = out.join(APNG);
    let apng = match apng::assemble(frames, &entries, end_ms, &path, opts.apng_limit) {
        Ok(Assembled::Written { bytes, .. }) => Ok((path, bytes)),
        Ok(Assembled::TooLarge { bytes }) => Err(format!("frames add up to {} MB, more than an APNG should be: watch the player", bytes / (1024 * 1024))),
        Ok(Assembled::Empty) => Err("no frames were recorded".into()),
        Err(e) => Err(e),
    };
    Ok(Built { player, apng, frames: entries.len(), end_ms })
}

/// How the page at `out` links to files in `frames`: a relative path
/// when it is inside, else a `file://` URL.
fn base(frames: &Path, out: &Path) -> String {
    match frames.strip_prefix(out) {
        Ok(rel) if rel.as_os_str().is_empty() => String::new(),
        Ok(rel) => format!("{}/", nova_paths::uri::percent_encode(std::os::unix::ffi::OsStrExt::as_bytes(rel.as_os_str()))),
        Err(_) => format!("{}/", nova_paths::uri::file_uri(frames)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_links_to_its_frames() {
        assert_eq!(base(Path::new("/s/t"), Path::new("/s/t")), "");
        assert_eq!(base(Path::new("/s/t/video"), Path::new("/s/t")), "video/");
        assert_eq!(base(Path::new("/x/a b#1"), Path::new("/s")), "file:///x/a%20b%231/");
    }

    #[test]
    fn a_frames_folder_becomes_a_player_and_an_apng() {
        let dir = std::env::temp_dir().join(format!("nova-record-build-{}", std::process::id()));
        let frames = dir.join("video");
        std::fs::create_dir_all(&frames).unwrap();
        let mut index = String::new();
        for (t, (x, y, w, h), key, rgb) in [(0, (0, 0, 8, 6), true, [1, 2, 3]), (300, (1, 1, 2, 2), false, [200, 0, 0])] {
            let e = Entry { t, file: Entry::file_name(t), x, y, w, h, key };
            std::fs::write(frames.join(&e.file), apng::tests::solid(w, h, rgb)).unwrap();
            index.push_str(&e.line());
        }
        std::fs::write(frames.join(index::INDEX), index).unwrap();
        std::fs::write(frames.join(index::SUMMARY), r#"{"id":1,"frames":2,"path":"x","duration_ms":4000}"#).unwrap();
        let opts = Options { title: "Тест".into(), markers: vec![Marker { t: 100, kind: "step".into(), label: "Шаг".into() }], ..Options::default() };
        let built = build(&frames, &dir, &opts).unwrap();
        assert_eq!((built.frames, built.end_ms), (2, 4000));
        let page = std::fs::read_to_string(&built.player).unwrap();
        assert!(page.contains("\"base\":\"video/\"") && page.contains("frame-0000300.png"), "{page}");
        let (apng, bytes) = built.apng.unwrap();
        assert_eq!(std::fs::metadata(&apng).unwrap().len(), bytes);
        let none = build(&frames, &dir, &Options { apng_limit: 0, ..Options::default() }).unwrap();
        assert!(none.apng.unwrap_err().contains("player"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
