// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a frame's time on the main thread went to (`NOVA_PROFILE`): the
//! shell's scene laid out, the wallpaper, the glass, the windows' content
//! (their buffers imported), the GPU commands of the frame and its queueing.
//! Each step adds its time to the frame being drawn ([`time`]); the backend
//! hands the frame's sums to the statistics once it is drawn ([`take`]),
//! which keep each step's average and worst frame.
//!
//! The sums live in the main thread's own storage, so the render code that
//! times a step needs no handle to the statistics; with the profile off
//! ([`set_on`]) a step costs one read of a flag and no clock.

use std::{cell::Cell, fmt, time::{Duration, Instant}};

/// A part of a frame's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The shell's scene laid out (`nova_shell_ui::build`).
    Shell,
    Wallpaper,
    /// Panes of glass made, finished or drawn again.
    Glass,
    /// Windows' content: their surfaces' elements, buffers imported.
    Windows,
    /// What lies still drawn into the flat layer (`render::compose`):
    /// its draws are queued here, the GPU runs them
    /// with the frame's own.
    Compose,
    /// The frame's elements drawn (the backend's render call).
    Render,
    /// The frame queued for its vblank.
    Queue,
}

const STEPS: [Step; N] = [Step::Shell, Step::Wallpaper, Step::Glass, Step::Windows, Step::Compose, Step::Render, Step::Queue];
/// How many steps a frame is timed in.
const N: usize = 7;

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Shell => "shell",
            Step::Wallpaper => "wallpaper",
            Step::Glass => "glass",
            Step::Windows => "windows",
            Step::Compose => "compose",
            Step::Render => "render",
            Step::Queue => "queue",
        }
    }
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static FRAME: Cell<[Duration; N]> = const { Cell::new([Duration::ZERO; N]) };
}

/// Steps are timed from now on (`true`) or not.
pub fn set_on(on: bool) {
    ON.with(|o| o.set(on));
    FRAME.with(|f| f.set([Duration::ZERO; N]));
}

/// Run `f`, adding its time to `step` of the frame being drawn.
pub fn time<T>(step: Step, f: impl FnOnce() -> T) -> T {
    if !ON.with(Cell::get) {
        return f();
    }
    let t = Instant::now();
    let out = f();
    add(step, t.elapsed());
    out
}

/// Add `d` to `step` of the frame being drawn.
pub fn add(step: Step, d: Duration) {
    if ON.with(Cell::get) {
        let i = STEPS.iter().position(|s| *s == step).expect("every step is listed");
        FRAME.with(|f| {
            let mut sums = f.get();
            sums[i] += d;
            f.set(sums);
        });
    }
}

/// The frame drawn: its sums, the next frame counting from zero.
pub fn take() -> [Duration; N] {
    FRAME.with(|f| f.replace([Duration::ZERO; N]))
}

/// Each step's average and worst frame of a period, and the panes of
/// glass made in it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Steps {
    total: [Duration; N],
    max: [Duration; N],
    frames: u32,
    /// Backdrops made anew, and of them made again only in part.
    made: u64,
    parts: u64,
    /// Of those made, the ones made by frames that built the scene.
    scene: u64,
    /// The GPU's own time of the frames (headless, `NOVA_PROFILE_GPU`):
    /// sum, worst, how many.
    gpu: (f64, f64, u32),
}

impl Steps {
    /// One drawn frame's sums ([`take`]).
    pub fn frame(&mut self, sums: [Duration; N]) {
        for (i, d) in sums.into_iter().enumerate() {
            self.total[i] += d;
            self.max[i] = self.max[i].max(d);
        }
        self.frames += 1;
    }

    /// The GPU took `ms` for a frame (headless, `NOVA_PROFILE_GPU`).
    pub fn gpu(&mut self, ms: f64) {
        self.gpu = (self.gpu.0 + ms, self.gpu.1.max(ms), self.gpu.2 + 1);
    }

    /// Backdrops a frame made anew, `parts` of them only in part
    /// (`nova_render::Backdrop::parts`); `scene`: the frame built the scene.
    pub fn glass(&mut self, made: u64, parts: u64, scene: bool) {
        self.made += made;
        self.parts += parts;
        if scene {
            self.scene += made;
        }
    }
}

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let n = self.frames.max(1) as f64;
        write!(f, "steps max (avg)")?;
        for (i, step) in STEPS.iter().enumerate() {
            write!(f, "{}{} {:.2} ({:.2})", if i == 0 { " " } else { ", " }, step.name(), ms(self.max[i]), ms(self.total[i]) / n)?;
        }
        write!(f, " ms, glass made {} (in part {}, in scene frames {})", self.made, self.parts, self.scene)?;
        let (sum, max, n) = self.gpu;
        if n > 0 {
            write!(f, ", gpu avg {:.2} max {:.2} ms", sum / f64::from(n), max)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn off_times_nothing() {
        set_on(false);
        assert_eq!(time(Step::Glass, || 7), 7);
        add(Step::Shell, MS);
        assert_eq!(take(), [Duration::ZERO; N]);
    }

    #[test]
    fn a_frame_sums_its_steps_and_the_period_keeps_the_worst() {
        set_on(true);
        add(Step::Glass, MS);
        add(Step::Glass, 2 * MS);
        add(Step::Render, MS);
        let mut steps = Steps::default();
        steps.frame(take());
        assert_eq!(take(), [Duration::ZERO; N], "taken: the next frame counts from zero");
        add(Step::Glass, MS);
        steps.frame(take());
        set_on(false);
        let line = steps.to_string();
        assert!(line.contains("glass 3.00 (2.00)"), "{line}");
        assert!(line.contains("render 1.00 (0.50)"), "{line}");
        assert!(line.starts_with("steps max (avg) shell 0.00 (0.00)"), "{line}");
        // #891: a check compares glass per frame by the kind of frame.
        steps.glass(3, 2, true);
        steps.glass(4, 0, false);
        assert!(steps.to_string().ends_with("ms, glass made 7 (in part 2, in scene frames 3)"), "{}", steps);
    }
}
