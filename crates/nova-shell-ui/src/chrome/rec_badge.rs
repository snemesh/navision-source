// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The top bar's recording pill: while a screen recording the user
//! started runs, a pill left of the «dev» badge (of the tray, of the right
//! pill) with a red dot, the time it runs and a stop square; a click on it
//! stops the recording, as the Mac's stop button in its menu bar does. It
//! stays in the minimal bar: a recording is not decoration.

use super::top_bar::{line, Line};
use super::*;

/// Between the pill and the next pill to its right.
const APART: f32 = 8.0;
/// Between the pill's edge and what is in it.
const PAD: f32 = 10.0;
const DOT: f32 = 8.0;
const STOP: f32 = 14.0;
const GAP: f32 = 7.0;

/// The time a recording runs: «0:07», «12:30», «1:02:03».
pub(super) fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The pill ending [`APART`] left of `edge` while a recording runs
/// ([`ShellInput::recording`]).
pub(super) fn badge(c: &mut Ctx, m: &mut dyn Measure, edge: f32) {
    let Some(seconds) = c.input.recording else { return };
    let Line { y, h, mid } = line(c);
    let style = TextStyle { mono: true, ..c.ts(12.0, 600, c.text_color()) };
    let time = clock(seconds);
    let text_w = m.text_width(&time, &style);
    let w = PAD + DOT + GAP + text_w + GAP + STOP + PAD;
    let pill = RectF::new(edge - APART - w, y, w, h);
    c.glass_pane("bar-rec", pill, h / 2.0, &c.glass_drops());
    let hit = Hit { rect: pill, action: Action::StopRecording };
    if c.hovered(hit.rect, &hit.action) {
        c.hover_plate("bar-rec-hover", RectF::new(pill.x + 4.0, mid - 12.0, w - 8.0, 24.0));
    }
    let red = c.input.theme.accent.danger;
    let mut x = pill.x + PAD;
    c.plate("bar-rec-dot", RectF::new(x, mid - DOT / 2.0, DOT, DOT), PlateStyle::fill(DOT / 2.0, red, red));
    x += DOT + GAP;
    c.text((x, mid - 12.0 * 1.3 / 2.0), time, style);
    x += text_w + GAP;
    c.icon(RectF::new(x, mid - STOP / 2.0, STOP, STOP), Icon::Stop, c.text_color());
    c.hits.push(hit);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(7), "0:07");
        assert_eq!(clock(750), "12:30");
        assert_eq!(clock(3723), "1:02:03");
    }

    #[test]
    fn no_recording_no_pill() {
        let t = theme();
        let s = build(&input(&t, &[]), &mut Mono);
        assert!(plate(&s, "bar-rec").is_none());
        assert!(!s.hits.iter().any(|h| h.action == Action::StopRecording));
    }

    #[test]
    fn a_recording_shows_its_time_left_of_the_right_pill_and_stops_on_a_click() {
        let t = theme();
        let s = build(&ShellInput { recording: Some(65), ..input(&t, &[]) }, &mut Mono);
        let (pill, right) = (plate(&s, "bar-rec").expect("the pill"), plate(&s, "bar-right").unwrap());
        assert_eq!(pill.x + pill.w + APART, right.x);
        assert_eq!((pill.y, pill.h), (right.y, right.h), "a pill of the bar");
        assert!(texts(&s).contains(&"1:05"));
        assert!(plate(&s, "bar-rec-dot").is_some());
        assert_eq!(s.hit_test(pill.x + 3.0, pill.y + pill.h / 2.0), Some(&Action::StopRecording));
    }

    #[test]
    fn it_stands_left_of_the_dev_badge() {
        let t = theme();
        let s = build(&ShellInput { recording: Some(1), dev_build: true, ..input(&t, &[]) }, &mut Mono);
        let (pill, dev) = (plate(&s, "bar-rec").unwrap(), plate(&s, "bar-dev").unwrap());
        assert_eq!(pill.x + pill.w + APART, dev.x);
    }

    #[test]
    fn the_minimal_bar_keeps_it() {
        let t = theme();
        let s = build(&ShellInput { recording: Some(3), bar_away: Away::GONE, ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&s, "bar-rec").is_some() && s.hits.iter().any(|h| h.action == Action::StopRecording));
    }
}
