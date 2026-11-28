// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The look's level on this GPU, on the frame path: each frame a monitor
//! shows is heard by the governor (`nova_shell_live::quality`), which
//! steps the glass and what moves on its own down while frames miss their
//! vblank and back up after a long clean run (issue #1627). A change is
//! said in the log with its numbers, and the level is remembered per GL
//! renderer, so a weak machine starts where it was left.
//!
//! Only frames heard here count. A monitor's (`backend/udev`) tells each
//! frame drawn for a vblank; headless frames are heard only for checks
//! (`NOVA_QUALITY_HEADLESS=1`, `scripts/check-quality`): there a frame's
//! cost against a virtual vblank is the CPU's, and llvmpipe on a busy
//! runner would make other checks' glass plain. Remote Navision's server
//! hears none — its client draws the glass on its own GPU — so its
//! programs keep their look.
//!
//! Nothing here runs without frames: the governor counts them, and a
//! screen that stands still hears nothing and wakes nothing.

use super::clock::pace::Landing;
use nova_shell_live::quality::{Governor, Quality, Sample, CLIMB_FIRST};
use std::{collections::BTreeMap, path::PathBuf};

pub use nova_shell_live::quality::Quality as Level;

/// The look's level: the governor and the GPU it learned on.
#[derive(Debug)]
pub struct Regulator {
    governor: Governor,
    /// The GL renderer drawn with (`GL_RENDERER`), once a monitor's backend
    /// said it: the level is remembered under it.
    renderer: Option<String>,
    /// The person asked for the blur, as last heard.
    pinned: bool,
    /// Headless frames are heard (checks only).
    headless: bool,
}

impl Default for Regulator {
    fn default() -> Self {
        Self::from_env()
    }
}

/// Where the levels are remembered, by GL renderer: the state folder, not
/// settings — the person did not choose it.
fn state_file() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("quality.json")
}

impl Regulator {
    /// A regulator at the whole look. Checks may hear headless frames
    /// (`NOVA_QUALITY_HEADLESS=1`) and climb back sooner
    /// (`NOVA_QUALITY_CLIMB=N` clean frames instead of [`CLIMB_FIRST`]).
    pub fn from_env() -> Self {
        let headless = std::env::var("NOVA_QUALITY_HEADLESS").is_ok_and(|v| v == "1");
        let climb = std::env::var("NOVA_QUALITY_CLIMB").ok().and_then(|v| v.parse().ok()).unwrap_or(CLIMB_FIRST);
        Self { governor: Governor::new(Quality::Full).climbing_after(climb), renderer: None, pinned: false, headless }
    }

    /// The level to draw at.
    pub fn level(&self) -> Level {
        self.governor.level()
    }

    /// Whether a headless backend's frames count ([`Self::landed`]).
    pub fn hears_headless(&self) -> bool {
        self.headless
    }

    /// A monitor's backend draws with GL renderer `name`: start from the
    /// level left on it last time. Read once, at the backend's start,
    /// before the first frame (a small file, as `settings.json` is).
    pub fn drawing_with(&mut self, name: &str) -> Option<Level> {
        self.renderer = Some(name.to_string());
        let kept = read(&state_file()).get(name).copied().filter(|&q| q != Quality::Full)?;
        tracing::info!(level = kept.name(), gl_renderer = name, "quality: starting where this GPU was left");
        self.governor = Governor::new(kept).climbing_after(self.governor.climb_first());
        (self.level() != Quality::Full).then(|| self.level())
    }

    /// A frame drawn for a vblank landed (`None`: it was not drawn for
    /// one); `variable`: under variable refresh, where a frame shown
    /// later than planned is the refresh following it, not a miss;
    /// `pinned`: the person asked for the blur (`glass.blur_in_vm`). The
    /// new level comes back when it changed.
    pub fn landed(&mut self, landing: Option<Landing>, variable: bool, pinned: bool) -> Option<Level> {
        if pinned != self.pinned {
            self.pinned = pinned;
            if let Some(level) = self.governor.pin(pinned) {
                tracing::info!(level = level.name(), pinned, "quality: glass.blur_in_vm");
                return Some(level);
            }
        }
        let landing = landing.filter(|_| !variable)?;
        let step = self.governor.heard(Sample { late: landing.late > 0 })?;
        let percent = 100.0 * step.late as f64 / step.of.max(1) as f64;
        if step.to > step.from {
            tracing::info!(from = step.from.name(), to = step.to.name(), late = step.late, of = step.of, percent,
                "quality: frames miss their vblank, the look steps down");
        } else {
            tracing::info!(from = step.from.name(), to = step.to.name(), late = step.late, of = step.of, percent,
                "quality: frames land on time again, the look steps up");
        }
        if let Some(name) = self.renderer.clone() {
            remember(name, step.to);
        }
        Some(step.to)
    }
}

/// The levels remembered in `path`, by GL renderer; nothing when unread.
fn read(path: &std::path::Path) -> BTreeMap<String, Quality> {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Remember `level` for renderer `name`, on a thread of its own: the
/// compositor's loop does not wait for the disk.
fn remember(name: String, level: Quality) {
    let spawned = nova_panic::spawn("nova-quality-save", move || {
        let path = state_file();
        let mut levels = read(&path);
        levels.insert(name, level);
        let saved = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
            let text = serde_json::to_vec_pretty(&levels).map_err(std::io::Error::other)?;
            nova_paths::file::write_atomic(&path, &text)
        });
        if let Err(err) = saved {
            tracing::warn!(%err, path = %path.display(), "quality: cannot remember the level");
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "quality: cannot start the thread that remembers the level");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landing(late: u32) -> Option<Landing> {
        Some(Landing { late, off_ms: 0.0, slack_ms: None })
    }

    fn regulator() -> Regulator {
        Regulator { governor: Governor::default(), renderer: None, pinned: false, headless: false }
    }

    #[test]
    fn late_frames_step_the_look_down_and_vrr_frames_do_not_count() {
        let mut r = regulator();
        let vrr: Vec<_> = (0..1000).filter_map(|_| r.landed(landing(1), true, false)).collect();
        assert!(vrr.is_empty(), "variable refresh: shown later is not a miss");
        assert!((0..1000).filter_map(|_| r.landed(None, false, false)).next().is_none(), "not drawn for a vblank");
        let steps: Vec<_> = (0..1000).filter_map(|_| r.landed(landing(1), false, false)).collect();
        assert_eq!(steps, [Quality::Frugal, Quality::Plain, Quality::Still]);
    }

    #[test]
    fn the_blur_asked_for_keeps_the_whole_look() {
        let mut r = regulator();
        (0..1000).for_each(|_| {
            let _ = r.landed(landing(1), false, false);
        });
        assert_eq!(r.level(), Quality::Still);
        assert_eq!(r.landed(landing(1), false, true), Some(Quality::Full), "pinned at once");
        assert!((0..1000).filter_map(|_| r.landed(landing(1), false, true)).next().is_none());
        assert_eq!(r.landed(landing(0), false, false), Some(Quality::Still), "let go: where the frames left it");
    }

    #[test]
    fn levels_are_remembered_by_renderer() {
        let dir = std::env::temp_dir().join(format!("nova-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quality.json");
        std::fs::write(&path, r#"{"llvmpipe (LLVM 20)": "plain", "AMD Radeon": "full"}"#).unwrap();
        let levels = read(&path);
        assert_eq!(levels.get("llvmpipe (LLVM 20)"), Some(&Quality::Plain));
        assert_eq!(levels.get("AMD Radeon"), Some(&Quality::Full));
        std::fs::write(&path, "not json").unwrap();
        assert!(read(&path).is_empty(), "an unreadable file is nothing remembered");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
