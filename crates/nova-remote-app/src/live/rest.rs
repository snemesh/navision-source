// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What wakes the window while nothing moves: nothing (CLAUDE.md, rule 2).
//! The agents' ring asks for a frame at each of its steps, not at every
//! refresh (#2388), and the desk of a session that is over wakes nothing
//! on the pages (#2390).

use super::testkit::*;
use super::*;
use nova_paint::WallpaperLook;
use nova_remote_protocol::scene::local::bar::Agents;
use nova_remote_protocol::scene::local::{Model, Part};
use nova_remote_protocol::scene::{Runs, Wall};
use nova_shell_live::spin::SPIN;
use nova_theme::{Color, WallStyle};

/// The bar with agents at work: its ring turns.
fn busy_bar() -> Model {
    let Model::Bar(mut bar) = bar() else { unreachable!() };
    bar.agents = Agents { count: 1, busy: true, working: 1, ..Agents::default() };
    Model::Bar(bar)
}

/// A wallpaper whose stars this side twinkles on its own clock.
fn twinkling() -> Wall {
    let look = WallpaperLook::new(WallStyle::Satin, Color::hex(0x101020), &[Color::hex(0x202040); 3], true);
    Wall { look, phase: 1.5, dust: true, time: 10.0, runs: Runs { twinkle: true, drift: false }, change: 0, before: None, ago_ms: 0 }
}

/// A live session whose desk shows the bar with its ring turning, and a
/// twinkling wallpaper when `wall`; drawn once at the time it gives.
fn desk(wall: bool) -> (Live, Instant) {
    let (mut live, _sent) = wired();
    let t0 = Instant::now();
    welcomed(&mut live, Offers::default(), t0);
    let mut f = frame(1, &[Part::Bar], vec![busy_bar()]);
    f.look = Some(Box::new(look(true)));
    f.wall = wall.then(twinkling);
    assert!(arrive(&mut live, f, t0), "the harness: the frame is taken");
    draw(&mut live, t0);
    (live, t0)
}

#[test]
fn the_agents_ring_asks_for_a_frame_at_its_steps_only() {
    let (mut live, t0) = desk(false);
    for n in [1, 8, 16, 40] {
        let now = t0 + ms(n);
        assert!(!draw(&mut live, now), "{n} ms after a step the ring stands: no frame at the next refresh");
        let next = live.next_move(now);
        assert!(next.is_some_and(|at| at > now && at <= now + SPIN.1), "its next step wakes the window: {:?}", next.map(|at| at - now));
    }
    // It does turn: a second on, the bar is drawn 15 steps further.
    let before = live.prims(&mut Mono, t0).to_vec();
    draw(&mut live, t0 + SPIN.1 * 3);
    assert_ne!(live.prims(&mut Mono, t0 + SPIN.1 * 3), before, "three steps on the ring is drawn turned");
}

#[test]
fn a_session_that_is_over_wakes_nothing_on_the_pages() {
    let (mut live, t0) = desk(true);
    let now = t0 + ms(1000);
    assert!(live.next_move(now).is_some(), "the harness: in the session the wallpaper and the ring wake the window");
    live.disconnect(now);
    for n in [0, 16, 1000, 30_000] {
        let later = now + ms(n);
        assert_eq!(live.next_move(later), None, "{n} ms after «Отключиться», on the list of servers: nothing here moves");
    }
}
