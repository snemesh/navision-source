// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Screen recordings for agents: `record_start` records the screen (or a
//! part of it) while the agent works, `record_mark` marks a moment,
//! `record_stop` ends it and makes two things of it — `player.html`, the
//! whole recording to watch, and `timeline.md` with a few whole pictures
//! in `llm/`, what a model reads instead of every frame (`nova_record::digest`).
//! `record_digest` tells a recording again with another budget or a part
//! of it.
//!
//! - [`live`]: the recordings under way; hears the hands' gestures.

mod live;

pub use live::{Nova, Records};

use super::{test::folder, text, Args, Tool, ToolSet};
use live::{Ended, Spec, FRAMES};
use nova_record::digest::{self, Kind, Rules};
use serde_json::Value;
use std::{path::Path, sync::Arc};

/// Where recordings are kept, in the videos folder.
pub const SUBFOLDER: &str = "NovaOS Recordings";
/// A model reads a recording by these pictures at most, unless asked.
const MAX_FRAMES: usize = 40;

pub struct Record {
    records: Arc<Records>,
}

impl Record {
    pub fn new(records: Arc<Records>) -> Self {
        Self { records }
    }
}

impl ToolSet for Record {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("record_start", "Record the screen while you work, to show afterwards what you did: a monitor (the active one unless output says otherwise) or a region of the desktop. Every gesture of the hands (click, type_text, press_keys…) goes onto the recording's timeline by itself; record_mark marks a moment; record_stop ends it. Frames are taken only when the screen changes. Recordings go to ~/Videos/NovaOS Recordings unless folder says otherwise. Up to 4 at once; one ends by itself when this server stops.")
                .optional("title", "string", "What is recorded, in the user's language: the folder's and the timeline's name")
                .optional("output", "string", "The monitor to record, by name (outputs lists them)")
                .optional("x", "number", "A region instead: its desktop x, logical pixels (a window's frame from windows records that window's place)")
                .optional("y", "number", "The region's desktop y")
                .optional("w", "number", "The region's width")
                .optional("h", "number", "The region's height")
                .optional("fps", "integer", "Frames a second at most for the player and timeline.md while the screen changes: 8 by default, up to 30")
                .optional("size", "integer", "The longest side of a frame, pixels: 1280 by default")
                .optional("folder", "string", "Where to make the recording's folder (absolute or ~/…)")
                .optional("video", "boolean", "Also a full video, video.mp4, encoded on the GPU (default true; with no GPU there is none, the rest still works)")
                .optional("video_fps", "integer", "The video's frames a second at most while the screen changes: 60 by default, up to 120")
                .optional("audio", "string", "Sound in the video: none (default), mic, system (what the machine plays: a player, a browser) or both. Only when the user asked for sound")
                .json(),
            Tool::new("record_mark", "Mark this moment in the recording, e.g. \"здесь кнопка не нажимается\": the timeline keeps the screen as it is now with these words.")
                .arg("text", "string", "What this moment shows, in the user's language")
                .optional("id", "integer", "The recording; every one under way by default")
                .json(),
            Tool::new("record_stop", "End a recording (the last one started unless id says otherwise). Its folder gets player.html (the whole recording, with your gestures and marks on its timeline) and timeline.md: a few whole pictures in llm/ — after each gesture once the screen settled, at marks, after big changes and once a second while something moves — with the gestures and marks between them. Read timeline.md and its pictures to see what happened, instead of watching every frame.")
                .optional("id", "integer", "The recording")
                .optional("max_frames", "integer", "Pictures in timeline.md at most: 40 by default")
                .json(),
            Tool::new("record_digest", "Make timeline.md and llm/ of a recording again: another budget of pictures, a picture more or less often while something moves, or only a part of the recording. Replaces the ones there.")
                .arg("folder", "string", "The recording's folder, as record_stop gave it")
                .optional("max_frames", "integer", "Pictures at most: 40 by default, 0 for no limit")
                .optional("every_s", "number", "While the screen keeps changing, a picture at least this often, seconds: 1 by default")
                .optional("from_s", "number", "Only from this second of the recording")
                .optional("to_s", "number", "Only to this second")
                .json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "record_start" => self.start(args),
            "record_mark" => self.mark(args),
            "record_stop" => self.stop(args),
            "record_digest" => self.again(args),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// Arguments that may be missing.
fn int(args: &Value, key: &str) -> Result<Option<u64>, String> {
    if args[key].is_null() { Ok(None) } else { Args(args).int(key).map(Some) }
}

fn number(args: &Value, key: &str) -> Result<Option<f64>, String> {
    if args[key].is_null() { Ok(None) } else { Args(args).number(key).map(Some) }
}

/// A text argument that may be missing; blank is missing.
fn words(args: &Value, key: &str) -> Result<Option<String>, String> {
    Ok((if args[key].is_null() { None } else { Some(Args(args).text(key)?) }).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

impl Record {
    fn start(&self, args: &Value) -> Result<String, String> {
        let region = match ["x", "y", "w", "h"].map(|k| number(args, k)) {
            [Ok(None), Ok(None), Ok(None), Ok(None)] => None,
            [Ok(Some(x)), Ok(Some(y)), Ok(Some(w)), Ok(Some(h))] => Some(nova_ipc::Frame { x: x as f32, y: y as f32, w: w as f32, h: h as f32 }),
            _ => return Err("a region is all of x, y, w, h (numbers), or none of them".into()),
        };
        let fps = int(args, "fps")?.unwrap_or(nova_ipc::DEFAULT_RECORD_FPS as u64).clamp(1, 30) as u32;
        let size = int(args, "size")?.unwrap_or(nova_ipc::DEFAULT_RECORD_SIZE as u64).clamp(64, 8192) as u32;
        let audio = words(args, "audio")?.map(|a| nova_record::video::Audio::parse(&a)).transpose()?.flatten();
        let video = match args["video"] {
            Value::Null | Value::Bool(true) => Some(nova_ipc::RecordVideo {
                fps: int(args, "video_fps")?.map_or(0, |f| f.clamp(1, 120) as u32),
                audio: audio.map(|a| a.name().into()),
                ..Default::default()
            }),
            Value::Bool(false) if audio.is_some() => return Err("sound goes into the video: leave video on for audio".into()),
            Value::Bool(false) => None,
            _ => return Err("video must be true or false".into()),
        };
        let spec = Spec { output: words(args, "output")?, region, fps, size, video };
        let title = words(args, "title")?.unwrap_or_else(|| crate::words::report::screen_recording().into());
        let parent = words(args, "folder")?.map_or_else(root, |f| nova_paths::xdg::expand_tilde(&f));
        let dir = folder::create(&parent, &folder::name(nova_time::local_now(), &title))?;
        match self.records.start(&spec, dir.clone(), title) {
            Ok(n) => Ok(format!("Recording {n} started into `{}`. Work as usual: your gestures go onto its timeline; record_mark marks a moment; record_stop ends it.", dir.display())),
            Err(why) => {
                // An empty folder of a recording that never began is no use.
                let _ = std::fs::remove_dir_all(&dir);
                Err(why)
            }
        }
    }

    fn mark(&self, args: &Value) -> Result<String, String> {
        let label = words(args, "text")?.ok_or("text must say what this moment shows")?;
        let n = int(args, "id")?;
        let count = self.records.note(n, Kind::Mark, &label)?;
        Ok(if count == 1 { "Marked.".into() } else { format!("Marked in {count} recordings.") })
    }

    fn stop(&self, args: &Value) -> Result<String, String> {
        let n = int(args, "id")?;
        let max = int(args, "max_frames")?.map_or(MAX_FRAMES, |m| m as usize);
        let Ended { n, title, folder, recorded } = self.records.stop(n)?;
        let r = recorded.map_err(|why| format!("Recording {n} failed: {why}"))?;
        let frames = folder.join(FRAMES);
        let markers: Vec<nova_record::Marker> = digest::events::read(&frames).into_iter().map(|e| nova_record::Marker { t: e.t, kind: kind_name(e.kind).into(), label: e.label }).collect();
        let mut out = format!("Recording {n} ended: {} frames over {:.1} s{}.", r.frames, r.duration_ms as f64 / 1000.0, r.stopped.map(|s| format!(" (stopped by itself: {s})")).unwrap_or_default());
        match nova_record::build(&frames, &folder, &nova_record::Options { title: title.clone(), markers, apng_limit: 0 }) {
            Ok(built) => out.push_str(&format!("\nTo watch: `{}`.", built.player.display())),
            Err(why) => out.push_str(&format!("\nNo player: {why}.")),
        }
        if let Some(v) = &r.video {
            out.push('\n');
            out.push_str(&video(v, &folder));
        }
        out.push('\n');
        out.push_str(&tell(&frames, &folder, title, Rules { max_frames: max, ..Rules::default() }));
        Ok(out)
    }

    fn again(&self, args: &Value) -> Result<String, String> {
        let folder = nova_paths::xdg::expand_tilde(&Args(args).text("folder")?);
        let frames = if folder.join(FRAMES).is_dir() { folder.join(FRAMES) } else { folder.clone() };
        if !frames.join(nova_record::index::INDEX).is_file() {
            return Err(format!("`{}` is not a recording: no {} in it", folder.display(), nova_record::index::INDEX));
        }
        let ms = |key: &str| number(args, key).map(|s| s.map(|s| (s.max(0.0) * 1000.0) as u64));
        let defaults = Rules::default();
        let rules = Rules {
            max_frames: int(args, "max_frames")?.map_or(MAX_FRAMES, |m| m as usize),
            every_ms: ms("every_s")?.unwrap_or(defaults.every_ms).max(100),
            from_ms: ms("from_s")?.unwrap_or(0),
            to_ms: ms("to_s")?.unwrap_or(u64::MAX),
            ..defaults
        };
        let title = folder.file_name().map_or_else(|| crate::words::report::screen_recording().into(), |n| n.to_string_lossy().into_owned());
        Ok(tell(&frames, &folder, title, rules))
    }
}

/// The video `v`, moved from the frames folder up into `folder`, in a few
/// words for the model.
fn video(v: &nova_ipc::RecordedVideo, folder: &Path) -> String {
    if v.frames == 0 {
        return format!("No video: {}.", v.error.as_deref().unwrap_or("no frame was encoded"));
    }
    let to = folder.join(nova_record::video::FILE);
    let path = match std::fs::rename(&v.path, &to) {
        Ok(()) => to,
        Err(_) => v.path.clone().into(),
    };
    let early = v.error.as_ref().map(|e| format!(" (ended early: {e})")).unwrap_or_default();
    let sound = match (&v.audio, &v.audio_error) {
        (None, _) => String::new(),
        (Some(a), None) => format!(", sound: {a}"),
        (Some(a), Some(e)) => format!(", sound {a}: {e}"),
    };
    format!("Video: `{}` — {} frames, {} {}×{}, {:.1} MB{sound}{early}.", path.display(), v.frames, v.codec, v.width, v.height, v.bytes as f64 / 1_048_576.0)
}

/// The digest of `frames` into `folder`, in a few words for the model.
fn tell(frames: &Path, folder: &Path, title: String, rules: Rules) -> String {
    match digest::digest(frames, folder, &digest::Options { title, rules }) {
        Ok(d) => format!(
            "For you: `{}` — {} pictures {}×{} (about {} tokens) for {} moments and {} gestures and marks, out of {} frames. Read it and the pictures it links.",
            d.markdown.display(),
            d.images,
            d.size.0,
            d.size.1,
            d.tokens,
            d.moments,
            d.events,
            d.frames
        ),
        Err(why) => format!("No timeline: {why}"),
    }
}

/// How the player names an event.
fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Action => "action",
        Kind::Mark => "info",
        Kind::Step => "step",
    }
}

/// «NovaOS Recordings» in the videos folder.
pub fn root() -> std::path::PathBuf {
    nova_paths::user_dirs::folder("VIDEOS").join(SUBFOLDER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record() -> Record {
        Record::new(Arc::new(Records::new(Box::new(live::tests::Fake))))
    }

    #[test]
    fn a_recording_starts_marks_and_stops_with_a_timeline() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = record();
        let started = r.start(&json!({ "title": "Корзина", "folder": dir.display().to_string() })).unwrap();
        assert!(started.starts_with("Recording 1 started into"), "{started}");
        let folder = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        assert!(folder.file_name().unwrap().to_string_lossy().ends_with("Корзина"));
        assert_eq!(r.mark(&json!({ "text": "здесь" })).unwrap(), "Marked.");
        // The fake writes no frames: the player and the timeline say why not.
        let stopped = r.stop(&json!({})).unwrap();
        assert!(stopped.contains("Recording 1 ended") && stopped.contains("No player") && stopped.contains("No timeline"), "{stopped}");
        assert!(r.again(&json!({ "folder": folder.display().to_string() })).unwrap_err().contains("not a recording"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_region_is_all_four_or_none() {
        let r = record();
        assert!(r.start(&json!({ "x": 1, "y": 2 })).unwrap_err().contains("x, y, w, h"));
        assert!(r.mark(&json!({ "text": "x" })).unwrap_err().contains("record_start"));
        assert!(r.mark(&json!({})).unwrap_err().contains("text"));
    }
}
