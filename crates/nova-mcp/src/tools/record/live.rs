// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The recordings this `nova-mcp` runs: each a compositor recording on a
//! connection of its own (if this process goes, they end with it), with
//! its folder and its clock. As a [`Watcher`] of the hands, every gesture
//! goes into the events of every recording under way, so the timeline
//! for a model says what the agent did and when.
//!
//! The compositor is behind [`Screen`]; [`Nova`] is the adapter.

use crate::words::report as w;
use crate::{
    host::{connect, nova},
    tools::{input::Watcher, test::words},
};
use nova_ipc::{GestureOutcome, Recorded, Request};
use nova_record::digest::{events, Event, Kind};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// The frames folder inside a recording's folder.
pub const FRAMES: &str = "frames";

/// What to record.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub output: Option<String>,
    pub region: Option<nova_ipc::Frame>,
    pub fps: u32,
    pub size: u32,
    /// A video too ([`nova_ipc::RecordVideo`]).
    pub video: Option<nova_ipc::RecordVideo>,
}

/// Starts recordings.
pub trait Screen: Send + Sync {
    /// Record `spec` into the frames folder `frames`.
    fn record(&self, spec: &Spec, frames: &Path) -> Result<Box<dyn Running>, String>;
}

/// A recording under way.
pub trait Running: Send {
    /// End it once every frame is written → what it wrote.
    fn stop(self: Box<Self>) -> Result<Recorded, String>;
}

struct Live {
    /// This process's number for it, as the model sees it.
    n: u64,
    title: String,
    folder: PathBuf,
    began: Instant,
    running: Box<dyn Running>,
}

/// A recording that ended, for its tool to tell.
pub struct Ended {
    pub n: u64,
    pub title: String,
    pub folder: PathBuf,
    pub recorded: Result<Recorded, String>,
}

pub struct Records {
    screen: Box<dyn Screen>,
    live: Mutex<(u64, Vec<Live>)>,
}

impl Records {
    pub fn new(screen: Box<dyn Screen>) -> Self {
        Self { screen, live: Mutex::new((0, Vec::new())) }
    }

    fn lock(&self) -> MutexGuard<'_, (u64, Vec<Live>)> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start recording into `folder` (made already) → its number.
    pub fn start(&self, spec: &Spec, folder: PathBuf, title: String) -> Result<u64, String> {
        let running = self.screen.record(spec, &folder.join(FRAMES))?;
        let began = Instant::now();
        let mut live = self.lock();
        live.0 += 1;
        let n = live.0;
        live.1.push(Live { n, title, folder, began, running });
        Ok(n)
    }

    /// Note `kind` with `label` now in recording `n`, or in every one
    /// under way → how many got it.
    pub fn note(&self, n: Option<u64>, kind: Kind, label: &str) -> Result<usize, String> {
        let at: Vec<(PathBuf, u64)> = {
            // One look under the lock: a recording started between two looks
            // would find `none_locked` with some under way and no number.
            let live = self.lock();
            let at: Vec<_> = live.1.iter().filter(|l| n.is_none_or(|n| l.n == n)).map(|l| (l.folder.join(FRAMES), l.began.elapsed().as_millis() as u64)).collect();
            if at.is_empty() {
                return Err(self.none_locked(&live.1, n));
            }
            at
        };
        for (frames, t) in &at {
            events::append(frames, &Event { t: *t, kind, label: label.into() }).map_err(|e| format!("{}: {e}", frames.display()))?;
        }
        Ok(at.len())
    }

    /// End recording `n`, or the last one started.
    pub fn stop(&self, n: Option<u64>) -> Result<Ended, String> {
        let live = {
            let mut live = self.lock();
            let i = match n {
                Some(n) => live.1.iter().position(|l| l.n == n),
                None => live.1.len().checked_sub(1),
            };
            let Some(i) = i else { return Err(self.none_locked(&live.1, n)) };
            live.1.remove(i)
        };
        // Waiting for the writer happens without the lock.
        Ok(Ended { n: live.n, title: live.title, folder: live.folder, recorded: live.running.stop() })
    }

    /// The recordings under way: number, folder, seconds.
    pub fn running(&self) -> Vec<(u64, PathBuf, Duration)> {
        self.lock().1.iter().map(|l| (l.n, l.folder.clone(), l.began.elapsed())).collect()
    }

    fn none_locked(&self, live: &[Live], n: Option<u64>) -> String {
        let under_way: Vec<String> = live.iter().map(|l| l.n.to_string()).collect();
        match (n, under_way.is_empty()) {
            (_, true) => "No recording is under way: record_start one first.".into(),
            (Some(n), false) => format!("No recording {n}; under way: {}", under_way.join(", ")),
            (None, false) => unreachable!("some are under way"),
        }
    }
}

/// A recording shows a person what was done: the human manner while one runs.
impl crate::tools::manner::Human for Records {
    fn needs_human(&self) -> Option<String> {
        let live = self.lock();
        live.1.last().map(|l| format!("the screen is being recorded («{}»)", l.title))
    }
}

impl Watcher for Records {
    fn acted(&self, tool: &str, args: &Value, _took: Duration, outcome: Result<&GestureOutcome, &str>) {
        let mut label = words(tool, args);
        match outcome {
            Ok(o) if o.completed => {}
            Ok(o) => label.push_str(&format!(" ({})", w::interrupted(o.interrupted.as_deref().unwrap_or(w::stopped())))),
            Err(why) => label.push_str(&format!(" ({})", w::failed(why))),
        }
        // Nothing records: nothing to note, and that is no error here.
        let _ = self.note(None, Kind::Action, &label);
    }
}

/// The compositor the tools act on.
pub struct Nova;

impl Screen for Nova {
    fn record(&self, spec: &Spec, frames: &Path) -> Result<Box<dyn Running>, String> {
        let mut client = connect()?;
        let req = Request::Record {
            output: spec.output.clone(),
            region: spec.region,
            fps_max: spec.fps,
            max_size: spec.size,
            path: frames.to_string_lossy().into_owned(),
            detach: false,
            video: spec.video.clone(),
        };
        let id = client.record(&req).map_err(nova)?;
        Ok(Box::new(NovaRecording { client, id }))
    }
}

/// On a connection of its own: if this process goes, so does the recording.
struct NovaRecording {
    client: nova_ipc::Client,
    id: u64,
}

impl Running for NovaRecording {
    fn stop(mut self: Box<Self>) -> Result<Recorded, String> {
        self.client.stop_recording(self.id).map_err(nova)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A screen whose recordings write nothing and stop at once.
    pub struct Fake;

    impl Screen for Fake {
        fn record(&self, _: &Spec, frames: &Path) -> Result<Box<dyn Running>, String> {
            std::fs::create_dir_all(frames).map_err(|e| e.to_string())?;
            Ok(Box::new(FakeRunning(frames.to_path_buf())))
        }
    }

    struct FakeRunning(PathBuf);

    impl Running for FakeRunning {
        fn stop(self: Box<Self>) -> Result<Recorded, String> {
            Ok(Recorded { id: 1, path: self.0.display().to_string(), ..Recorded::default() })
        }
    }

    #[test]
    fn gestures_and_marks_go_into_every_recording_under_way() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-records-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Records::new(Box::new(Fake));
        let spec = Spec { output: None, region: None, fps: 8, size: 1280, video: None };
        assert!(r.note(None, Kind::Mark, "x").unwrap_err().contains("record_start"));
        let a = r.start(&spec, dir.join("a"), "A".into()).unwrap();
        let b = r.start(&spec, dir.join("b"), "B".into()).unwrap();
        r.acted("click", &serde_json::json!({ "x": 10, "y": 20 }), Duration::ZERO, Err("no socket"));
        assert_eq!(r.note(Some(b), Kind::Mark, "только в B").unwrap(), 1);
        let in_a = events::read(&dir.join("a").join(FRAMES));
        let in_b = events::read(&dir.join("b").join(FRAMES));
        assert_eq!(in_a.len(), 1);
        assert_eq!(in_a[0].label, "клик (10, 20) (ошибка: no socket)");
        assert_eq!(in_b.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::Action, Kind::Mark]);
        assert!(r.stop(Some(99)).err().unwrap().contains("under way: 1, 2"));
        assert_eq!(r.stop(None).unwrap().n, b, "the last one started");
        assert_eq!(r.stop(None).unwrap().n, a);
        assert!(r.stop(None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
