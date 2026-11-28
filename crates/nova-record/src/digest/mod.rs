// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A recording for a model: a few whole pictures instead of every frame.
//! A minute of an agent at work is a few hundred frames; a model needs the
//! dozen moments where something happened ([`pick`]), each a whole
//! picture ([`canvas`]), with the agent's gestures and marks ([`events`])
//! between them on a timeline ([`timeline`]).
//!
//! [`digest`] writes `llm/` with the pictures, `timeline.jsonl` and
//! `timeline.md` for a frames folder; again with other [`Rules`] (another
//! budget, a part of the recording) it replaces them.

pub mod canvas;
pub mod events;
pub mod pick;
pub mod timeline;

pub use events::{Event, Kind};
pub use pick::{Reason, Rules};

use crate::index;
use canvas::Canvas;
use pick::Moment;
use std::path::{Path, PathBuf};
use timeline::{Header, Shot};

/// The folder of the pictures, next to the timelines.
pub const IMAGES: &str = "llm";
/// A picture costs a model about its pixels over this in tokens.
const PIXELS_PER_TOKEN: u64 = 750;

/// How to tell a recording.
pub struct Options {
    pub title: String,
    pub rules: Rules,
}

impl Default for Options {
    fn default() -> Self {
        Self { title: "Запись экрана".into(), rules: Rules::default() }
    }
}

/// What [`digest`] wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Digest {
    /// `timeline.md`, the one to read.
    pub markdown: PathBuf,
    pub jsonl: PathBuf,
    /// Pictures written (a moment whose screen did not change shares the
    /// picture before).
    pub images: usize,
    /// Moments on the timeline with a picture.
    pub moments: usize,
    pub events: usize,
    /// Frames in the recording.
    pub frames: usize,
    pub size: (u32, u32),
    /// What the pictures cost a model, about.
    pub tokens: u64,
}

/// The pictures and timelines of the frames folder `frames` in `out`.
pub fn digest(frames: &Path, out: &Path, opts: &Options) -> Result<Digest, String> {
    let entries = index::read(frames).map_err(|e| format!("{}: {e}", frames.join(index::INDEX).display()))?;
    let rules = &opts.rules;
    let events: Vec<Event> = events::read(frames).into_iter().filter(|e| (rules.from_ms..=rules.to_ms).contains(&e.t)).collect();
    // How much each frame changed, then which to keep.
    let mut canvas = Canvas::default();
    let moments = entries.iter().map(|e| Ok(Moment { t: e.t, share: canvas.draw(frames, e)? })).collect::<Result<Vec<_>, String>>()?;
    let picks = pick::pick(&moments, &events, rules);

    let images = out.join(IMAGES);
    if images.exists() {
        std::fs::remove_dir_all(&images).map_err(|e| format!("{}: {e}", images.display()))?;
    }
    std::fs::create_dir_all(&images).map_err(|e| format!("{}: {e}", images.display()))?;
    let mut canvas = Canvas::default();
    let mut drawn = 0;
    let mut shown: Option<(Canvas, String, u64)> = None;
    let mut shots = Vec::with_capacity(picks.len());
    let mut written = 0;
    for p in &picks {
        while drawn <= p.frame {
            canvas.draw(frames, &entries[drawn])?;
            drawn += 1;
        }
        let t = entries[p.frame].t;
        let change = shown.as_ref().map_or(1.0, |(before, ..)| canvas.differs(before));
        if let Some((_, image, at)) = shown.as_ref().filter(|_| change < rules.min_share) {
            shots.push(Shot { t, image: image.clone(), reasons: p.reasons.clone(), change, same_as: Some(*at) });
            continue;
        }
        written += 1;
        let name = format!("{written:03}-{}.png", timeline::clock(t).replace([':', '.'], "-"));
        canvas.save(&images.join(&name))?;
        let image = format!("{IMAGES}/{name}");
        shots.push(Shot { t, image: image.clone(), reasons: p.reasons.clone(), change, same_as: None });
        shown = Some((canvas.clone(), image, t));
    }

    let size = (canvas.width, canvas.height);
    let tokens = written as u64 * (size.0 as u64 * size.1 as u64).div_ceil(PIXELS_PER_TOKEN);
    let end_ms = summary_end(frames).max(entries.last().map_or(0, |e| e.t)).min(rules.to_ms);
    let header = Header { title: &opts.title, end_ms, frames: entries.len(), size, images: written, tokens, every_ms: opts.rules.every_ms };
    timeline::write(out, &header, &shots, &events)?;
    Ok(Digest { markdown: out.join(timeline::MARKDOWN), jsonl: out.join(timeline::JSONL), images: written, moments: shots.len(), events: events.len(), frames: entries.len(), size, tokens })
}

/// The recording's length as its summary gives it; 0 without one.
fn summary_end(frames: &Path) -> u64 {
    #[derive(serde::Deserialize)]
    struct Summary {
        #[serde(default)]
        duration_ms: u64,
    }
    std::fs::read(frames.join(index::SUMMARY)).ok().and_then(|b| serde_json::from_slice::<Summary>(&b).ok()).map_or(0, |s| s.duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;

    fn png(w: u32, h: u32, px: [u8; 3]) -> Vec<u8> {
        let c = Canvas { width: w, height: h, rgb: px.repeat((w * h) as usize) };
        let dir = std::env::temp_dir().join(format!("nova-record-digest-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{w}x{h}-{}-{}-{}.png", px[0], px[1], px[2]));
        c.save(&path).unwrap();
        std::fs::read(&path).unwrap()
    }

    #[test]
    fn a_recording_becomes_a_few_pictures_and_a_timeline() {
        let dir = std::env::temp_dir().join(format!("nova-record-digest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = String::new();
        // A still screen; a click at 1000 opens a menu (frames to 1200);
        // at 3000 a frame that changed nothing; a mark at 4000.
        let frames = [(0, (0, 0, 16, 10), true, [0, 0, 0]), (1100, (2, 2, 6, 4), false, [200, 0, 0]), (1200, (2, 2, 6, 6), false, [200, 0, 0]), (3000, (15, 9, 1, 1), false, [0, 0, 0])];
        for (t, (x, y, w, h), key, px) in frames {
            let e = Entry { t, file: Entry::file_name(t), x, y, w, h, key };
            std::fs::write(dir.join(&e.file), png(w, h, px)).unwrap();
            index.push_str(&e.line());
        }
        std::fs::write(dir.join(index::INDEX), index).unwrap();
        std::fs::write(dir.join(index::SUMMARY), r#"{"id":1,"frames":4,"path":"x","duration_ms":5000}"#).unwrap();
        events::append(&dir, &Event { t: 1000, kind: Kind::Action, label: "клик (5, 5)".into() }).unwrap();
        events::append(&dir, &Event { t: 4000, kind: Kind::Mark, label: "меню открыто".into() }).unwrap();

        let d = digest(&dir, &dir, &Options::default()).unwrap();
        assert_eq!((d.frames, d.events, d.size), (4, 2, (16, 10)));
        assert_eq!(d.images, 2, "the start and the open menu: {d:?}");
        assert_eq!(d.moments, 3, "the mark and the end share the menu's picture");
        let names: Vec<String> = std::fs::read_dir(dir.join(IMAGES)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names.len(), 2);
        let md = std::fs::read_to_string(&d.markdown).unwrap();
        assert!(md.contains("после действия") && md.contains("экран почти тот же, что в 00:01.2") && md.contains("меню открыто"), "{md}");
        // Again with a smaller budget: the old pictures go.
        let d = digest(&dir, &dir, &Options { rules: Rules { max_frames: 1, ..Rules::default() }, ..Options::default() }).unwrap();
        assert_eq!(d.images, 1);
        assert_eq!(std::fs::read_dir(dir.join(IMAGES)).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
