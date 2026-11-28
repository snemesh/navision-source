// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar live on a clock: its [`CommandMotion`], the pose it gives
//! now, the tick that last stepped it, and whether its content changed
//! height since (the shape then follows from the height last drawn). Pure:
//! NovaOS's compositor (`chrome/command_bar/`) and a Remote Navision
//! client, which draws the bar itself, run the same one, each on its own
//! clock; what the bar shows (the query, the rows, Nova's answer) stays the
//! compositor's.

use super::*;
use nova_anim::Animated;
use std::time::Instant;

/// A tick longer than this steps the motion only this far: a frame that
/// came late (a busy machine, a client window hidden for a while) does not
/// jump the springs past their path. The compositor's own clamp, moved here.
const MAX_STEP: f32 = 0.1;

/// The command bar's motion as it runs on a clock.
#[derive(Debug, Clone)]
pub struct CommandLive {
    motion: CommandMotion,
    pose: CommandPose,
    last: Option<Instant>,
    /// Its content changed height: the shape follows from where it was drawn.
    resized: bool,
    /// Rows slide and fade, the shape grows (Settings' «Движение»), as it
    /// was when the bar opened.
    animate: bool,
}

impl CommandLive {
    /// A bar opening now out of `pill`; one on its way out (`from`, its
    /// [`CommandLive::way`]) turns back from where it is at its speed.
    /// Without `animate` it dissolves in place.
    pub fn opening(pill: RectF, from: Option<Animated>, animate: bool) -> Self {
        let motion = match (animate, from) {
            (false, _) => CommandMotion::still(pill),
            (true, Some(way)) => CommandMotion::reopening(pill, way),
            (true, None) => CommandMotion::opening(pill, 0.0),
        };
        let pose = motion.pose();
        Self { motion, pose, last: None, resized: false, animate }
    }

    /// Open and at rest out of `pill` at once, its rows still: what a
    /// compositor keeps while a Remote Navision client draws the motion itself.
    pub fn rest(pill: RectF) -> Self {
        let motion = CommandMotion::rest(pill);
        let pose = motion.pose();
        Self { motion, pose, last: None, resized: false, animate: false }
    }

    /// The rows are now the ones of `keys` (a key per row, the same for
    /// a row that stays); `old` are the rows shown until now. The ones that
    /// stay slide, new ones come in, the rest fade where they were.
    pub fn rows(&mut self, keys: &[u64], old: &[CommandRow]) {
        if self.animate {
            self.motion.rows(keys, old);
            self.resized |= old.len() != keys.len();
        }
    }

    /// Its content changed height (Nova's answer grew, a question gave way).
    pub fn resized(&mut self) {
        self.resized = true;
    }

    /// It ends: grows and fades where it is after a row ran (`launched`),
    /// else goes back into the pill.
    pub fn end(&mut self, launched: bool) {
        if launched { self.motion.launch() } else { self.motion.close() }
    }

    /// Move to `now`, the selection's plate heading for row `selected`;
    /// `drawn` is the height the bar was last drawn at. Returns whether it
    /// still moves.
    pub fn tick(&mut self, now: Instant, selected: usize, drawn: Option<f32>) -> bool {
        let dt = nova_anim::clock::since(self.last, now);
        self.last = Some(now);
        if self.animate {
            self.motion.select(selected);
            if let (true, Some(h)) = (std::mem::take(&mut self.resized), drawn) {
                self.motion.resize(h);
            }
        }
        let moving = self.motion.step(dt.min(MAX_STEP));
        self.pose = self.motion.pose();
        moving
    }

    /// It ended and faded away: nothing of it is drawn any more.
    pub fn finished(&self) -> bool {
        self.motion.finished()
    }

    /// How far out of the pill it is now, and how fast it goes.
    pub fn way(&self) -> Animated {
        self.motion.way()
    }

    /// The pose of the last tick.
    pub fn pose(&self) -> &CommandPose {
        &self.pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const PILL: RectF = RectF { x: 660.0, y: 8.0, w: 280.0, h: 34.0 };

    fn run(live: &mut CommandLive, mut now: Instant, secs: f32, drawn: Option<f32>) -> (Instant, bool) {
        let mut moving = true;
        for _ in 0..(secs * 120.0) as usize {
            now += Duration::from_micros(8_333);
            moving = live.tick(now, 0, drawn);
        }
        (now, moving)
    }

    fn row(title: &str) -> CommandRow {
        CommandRow { title: title.into(), tag: String::new(), face: CommandFace::Glyph(Icon::Grid) }
    }

    #[test]
    fn it_opens_settles_and_ends() {
        let t0 = Instant::now();
        let mut live = CommandLive::opening(PILL, None, true);
        live.rows(&[1, 2], &[]);
        live.tick(t0, 0, None);
        assert!(live.pose().open < 1.0, "it starts in the pill");
        let (t1, moving) = run(&mut live, t0, 2.0, None);
        assert!(!moving, "at rest: nothing ticks");
        assert!((live.pose().open - 1.0).abs() < 1e-3);
        live.end(false);
        run(&mut live, t1, 2.0, None);
        assert!(live.finished());
    }

    #[test]
    fn fewer_rows_follow_from_the_height_drawn() {
        let t0 = Instant::now();
        let mut live = CommandLive::opening(PILL, None, true);
        live.rows(&[1, 2, 3], &[]);
        let (t1, _) = run(&mut live, t0, 2.0, None);
        live.rows(&[1], &[row("a"), row("b"), row("c")]);
        live.tick(t1 + Duration::from_millis(8), 0, Some(200.0));
        assert_eq!(live.pose().height.map(|(from, _)| from), Some(200.0), "from the shape as last drawn");
    }

    #[test]
    fn with_less_motion_nothing_slides() {
        let t0 = Instant::now();
        let mut live = CommandLive::opening(PILL, None, false);
        live.rows(&[1, 2, 3], &[]);
        run(&mut live, t0, 1.0, None);
        live.rows(&[1], &[row("a"), row("b"), row("c")]);
        live.tick(t0 + Duration::from_secs(2), 0, Some(200.0));
        assert!(live.pose().height.is_none() && live.pose().gone.is_empty());
    }
}
