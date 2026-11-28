// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The video of a test session: the compositor records the active monitor
//! into `video/` of the session folder while the session runs (a frame
//! only when the screen changed, the pointer and the agent's halo in it);
//! at the end the frames become `player.html` and `session.apng` with the
//! session's steps, notes and gestures as markers, and the report links
//! each step to its moment (`player.html#t=12.3`); `timeline.md` with a
//! few pictures in `llm/` tells the same to a model (`nova_record::digest`).
//!
//! The recording is behind [`Recording`] (the compositor's adapter is in
//! `desk.rs`); turning frames into a player is `nova-record`'s, here in
//! the client, so the compositor never encodes more than single frames.

use super::{report::what, session::Session};
use nova_ipc::Recorded;
use nova_record::Marker;
use serde::Serialize;
use std::path::Path;

/// The folder of the frames, in the session folder.
pub const FRAMES: &str = "video";

/// A recording that runs.
pub trait Recording: Send {
    /// End it once every frame is written → what it wrote.
    fn stop(self: Box<Self>) -> Result<Recorded, String>;
}

/// The video as `session.json` and the report know it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Video {
    /// When the recording began, ms from the session's start: the
    /// player's 0.
    pub offset_ms: u64,
    /// The player, a file name in the session folder.
    pub player: Option<String>,
    pub apng: Option<String>,
    /// The timeline for a model, a file name in the session folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    pub frames: u64,
    pub dropped: u64,
    pub duration_ms: u64,
    /// Why there is no video or animation, or why it stopped early.
    pub note: Option<String>,
}

impl Video {
    /// No video, and why.
    pub fn none(why: String) -> Self {
        Video { offset_ms: 0, player: None, apng: None, timeline: None, frames: 0, dropped: 0, duration_ms: 0, note: Some(why) }
    }

    /// Seconds into the video of the session's moment `at_ms`.
    pub fn seconds(&self, at_ms: u64) -> f64 {
        at_ms.saturating_sub(self.offset_ms) as f64 / 1000.0
    }

    /// The player at the session's moment `at_ms`: `player.html#t=12.3`.
    pub fn link(&self, at_ms: u64) -> Option<String> {
        self.player.as_ref().map(|p| format!("{p}#t={:.1}", self.seconds(at_ms)))
    }
}

/// The steps, notes and gestures of `s` as the player's markers, on the
/// video's time (which began `offset` ms into the session).
pub fn markers(s: &Session, offset: u64) -> Vec<Marker> {
    let t = |at: u64| at.saturating_sub(offset);
    let mut out: Vec<Marker> = s.steps.iter().skip(1).map(|st| Marker { t: t(st.at_ms), kind: "step".into(), label: st.name.clone() }).collect();
    out.extend(s.notes.iter().map(|n| Marker { t: t(n.at_ms), kind: n.kind.name().into(), label: n.text.clone() }));
    out.extend(s.actions.iter().map(|a| Marker { t: t(a.at_ms), kind: "action".into(), label: what(a) }));
    out.sort_by_key(|m| m.t);
    out
}

/// The player and the animation in `folder` from what the recording
/// wrote, with the markers of `s`.
pub fn build(folder: &Path, s: &Session, offset: u64, recorded: Result<Recorded, String>) -> Video {
    let r = match recorded {
        Ok(r) => r,
        Err(why) => return Video { offset_ms: offset, ..Video::none(format!("the recording failed: {why}")) },
    };
    let mut video = Video { offset_ms: offset, player: None, apng: None, timeline: None, frames: r.frames, dropped: r.dropped, duration_ms: r.duration_ms, note: r.stopped.map(|s| format!("stopped early: {s}")) };
    let opts = nova_record::Options { title: crate::words::report::test(&s.plan.goal), markers: markers(s, offset), ..Default::default() };
    video.timeline = timeline(Path::new(&r.path), folder, &opts);
    match nova_record::build(Path::new(&r.path), folder, &opts) {
        Ok(built) => {
            video.player = Some(nova_record::PLAYER.into());
            match built.apng {
                Ok(_) => video.apng = Some(nova_record::APNG.into()),
                Err(why) => video.note = Some(video.note.map_or(why.clone(), |n| format!("{n}; {why}"))),
            }
        }
        Err(why) => video.note = Some(format!("no player: {why}")),
    }
    video
}

/// `timeline.md` in `folder` for the frames in `frames`, the markers as
/// its events → its name; `None` when it could not be made.
fn timeline(frames: &Path, folder: &Path, opts: &nova_record::Options) -> Option<String> {
    use nova_record::digest::{self, events, Event, Kind};
    for m in &opts.markers {
        let (kind, label) = match m.kind.as_str() {
            "step" => (Kind::Step, m.label.clone()),
            "action" => (Kind::Action, m.label.clone()),
            note => (Kind::Mark, format!("{note}: {}", m.label)),
        };
        events::append(frames, &Event { t: m.t, kind, label }).ok()?;
    }
    let d = digest::digest(frames, folder, &digest::Options { title: opts.title.clone(), ..Default::default() }).ok()?;
    d.markdown.file_name().map(|n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::super::session::{Capture, Kind, Outcome, Plan};
    use super::*;
    use serde_json::json;

    #[test]
    fn steps_notes_and_gestures_are_markers_on_the_videos_time() {
        let mut s = Session::new(Plan { goal: "Купить".into(), persona: None, app: None, capture: Capture::EveryStep, video: true }, String::new());
        s.step("Корзина", 3000);
        s.act("click", &json!({ "x": 10, "y": 20 }), 500, Outcome::Completed, 4000);
        s.note(Kind::Bug, "Не нажимается", None, 5000);
        let m = markers(&s, 1000);
        let seen: Vec<(u64, &str)> = m.iter().map(|m| (m.t, m.kind.as_str())).collect();
        assert_eq!(seen, [(2000, "step"), (2500, "action"), (4000, "bug")]);
        assert_eq!(m[1].label, "клик (10, 20)");
        let v = Video { offset_ms: 1000, player: Some("player.html".into()), ..Video::none(String::new()) };
        assert_eq!(v.link(13_345).as_deref(), Some("player.html#t=12.3"));
        assert_eq!(v.link(500).as_deref(), Some("player.html#t=0.0"), "before the recording began: its start");
        assert_eq!(Video::none("no".into()).link(5000), None);
    }
}
