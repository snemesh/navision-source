// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program's own cursor picture from the server ([`Cursor::Image`]) as a
//! window's custom cursor takes it: straight (not premultiplied) RGBA, one
//! pixel per logical point, since macOS sizes a custom cursor's image in
//! points; a picture drawn at scale 2 is averaged down to its points.
//!
//! [`Cursor::Image`]: nova_remote_protocol::scene::Cursor::Image

use nova_core::Rect;
use nova_paint::{Bitmap, PlateStyle, Prim};
use nova_remote_protocol::scene::AgentPointer;
use nova_shell_live::halo;
use nova_theme::Color;
use std::time::Instant;

/// A cursor picture ready for the window.
#[derive(Debug, PartialEq)]
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: u16,
    pub height: u16,
    /// In its pixels, inside it.
    pub hotspot: (u16, u16),
}

/// `bitmap` (premultiplied RGBA, `scale` of its pixels to a point) with
/// `hotspot` in its pixels, at a pixel per point; `None` when it is empty
/// or its sizes disagree.
pub fn picture(bitmap: &Bitmap, hotspot: (u32, u32), scale: f64) -> Option<Picture> {
    let (w, h) = (bitmap.width as usize, bitmap.height as usize);
    if w == 0 || h == 0 || Some(bitmap.rgba.len()) != crate::bitmaps::rgba_len(bitmap.width, bitmap.height) || !scale.is_finite() {
        return None;
    }
    let scale = scale.max(1.0);
    let side = |px: usize| ((px as f64 / scale).round() as usize).clamp(1, usize::from(u16::MAX));
    let (ow, oh) = (side(w), side(h));
    let mut rgba = Vec::with_capacity(ow * oh * 4);
    for oy in 0..oh {
        let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1));
        for ox in 0..ow {
            let (x0, x1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1));
            // The block's average, still premultiplied: edges blend right.
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                for p in bitmap.rgba[(y * w + x0) * 4..(y * w + x1) * 4].as_chunks::<4>().0 {
                    for (s, c) in sum.iter_mut().zip(p) {
                        *s += u32::from(*c);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let a = (sum[3] + n / 2) / n;
            let straight = |c: u32| ((c + n / 2) / n * 255 + a / 2).checked_div(a).map_or(0, |c| c.min(255) as u8);
            rgba.extend_from_slice(&[straight(sum[0]), straight(sum[1]), straight(sum[2]), a as u8]);
        }
    }
    let at = |px: u32, out: usize| ((f64::from(px) / scale).floor() as usize).min(out - 1) as u16;
    Some(Picture { rgba, width: ow as u16, height: oh as u16, hotspot: (at(hotspot.0, ow), at(hotspot.1, oh)) })
}

/// The agent's pointer on a screen and the halo round it, as its frames
/// tell them ([`nova_remote_protocol::scene::Frame::agent_pointer`]), run
/// on the shared [`halo::Halo`] from when each event came: `ago_ms` is how
/// long (motion time) the gesture had ended when the frame was sent
/// (`left_ms` is `u32::MAX` while the agent drives: full until the next
/// event). The same event in a later frame moves the pointer but does not
/// take its time off again.
#[derive(Debug, Default)]
pub struct AgentHalo {
    /// The last pointer told and the halo run from its event's first frame.
    told: Option<(AgentPointer, halo::Halo)>,
}

impl AgentHalo {
    /// A frame's `agent_pointer`, come at `now`; none: the agent's pointer
    /// is gone. A pointer at no place (not a finite position) is not drawn.
    pub fn take(&mut self, pointer: Option<AgentPointer>, now: Instant) {
        self.told = match (pointer, self.told.take()) {
            (Some(p), _) if !(p.pos.0.is_finite() && p.pos.1.is_finite()) => None,
            (Some(p), Some((was, halo))) if p.event == was.event => Some((p, halo)),
            (Some(p), _) => Some((p, halo::Halo::told(p.ago_ms, p.left_ms, now))),
            (None, _) => None,
        };
    }

    /// Where the agent's pointer is drawn at `now`, while its halo shows.
    pub fn pointer(&self, now: Instant) -> Option<(f32, f32)> {
        let (p, _) = self.told.as_ref()?;
        (self.alpha(now) > 0.0).then_some(p.pos)
    }

    /// How strong the halo is at `now`, 0 to 1 ([`nova_shell_live::halo::strength`]).
    pub fn alpha(&self, now: Instant) -> f32 {
        self.told.as_ref().map_or(0.0, |(_, h)| h.alpha(now))
    }

    /// It fades at `now`: a frame per vblank.
    pub fn fading(&self, now: Instant) -> bool {
        self.told.as_ref().is_some_and(|(_, h)| h.fading(now))
    }

    /// When it starts to fade or is gone, if that is still ahead.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        self.told.as_ref()?.1.next_change(now)
    }

    /// The halo's rings at `now` in the accent's `focus_on` colours, as the
    /// compositor draws them round a client's pointer (`agent/hands/halo.rs`,
    /// `elements`), first the outer one; none once it is gone.
    pub fn prims(&self, now: Instant, [from, to]: [Color; 2]) -> Vec<Prim> {
        let (Some((x, y)), alpha) = (self.pointer(now), self.alpha(now)) else { return Vec::new() };
        halo::RINGS
            .iter()
            .enumerate()
            .map(|(i, &(r, fill, edge))| Prim::Plate {
                id: format!("agent-halo-{i}"),
                rect: Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
                style: PlateStyle { ring: from.with_alpha(edge * alpha), ..PlateStyle::fill(r, from.with_alpha(fill * alpha), to.with_alpha(fill * alpha)) },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_at_one_keeps_its_pixels_and_loses_premultiplying() {
        // Opaque red, then half-transparent white (premultiplied: 128, 128, 128, 128).
        let bitmap = Bitmap::new(2, 1, vec![255, 0, 0, 255, 128, 128, 128, 128]);
        let p = picture(&bitmap, (1, 0), 1.0).unwrap();
        assert_eq!((p.width, p.height, p.hotspot), (2, 1, (1, 0)));
        assert_eq!(p.rgba, [255, 0, 0, 255, 255, 255, 255, 128]);
    }

    #[test]
    fn a_picture_at_two_is_averaged_to_its_points_with_its_hotspot() {
        // 4×2 at scale 2: the left block opaque blue, the right one clear.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            rgba.extend_from_slice(&[0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        let p = picture(&Bitmap::new(4, 2, rgba), (3, 1), 2.0).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(p.rgba, [0, 0, 255, 255, 0, 0, 0, 0]);
        assert_eq!(p.hotspot, (1, 0));
    }

    #[test]
    fn a_hotspot_past_the_picture_stays_inside_it() {
        let p = picture(&Bitmap::new(1, 1, vec![0, 0, 0, 255]), (9, 9), 1.0).unwrap();
        assert_eq!(p.hotspot, (0, 0));
    }

    // T31: the agent's halo on the Mac (inventory 43). The server tells
    // where the agent's pointer is and how long its halo has left when the
    // frame went (`Frame::agent_pointer`); the client runs the fade on its
    // own clock from when it came, as the compositor runs it from the end
    // of the gesture (`nova_shell_live::halo::Halo`), and draws its rings.

    use nova_paint::{PlateStyle, Prim};
    use nova_remote_protocol::scene::AgentPointer;
    use nova_shell_live::halo::{Halo, RINGS};
    use nova_theme::Color;
    use std::time::{Duration, Instant};

    const VIOLET: [Color; 2] = [Color::hex(0xA890F2), Color::hex(0x7255D8)];

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn told(event: u32, pos: (f32, f32), ago_ms: u32, left_ms: u32) -> AgentPointer {
        AgentPointer { pos, event, ago_ms, left_ms }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// The rings the compositor draws round a client's pointer at `pos`
    /// at strength `alpha` (`agent/hands/halo.rs`, `elements`).
    fn rings(pos: (f32, f32), alpha: f32, [from, to]: [Color; 2]) -> Vec<Prim> {
        RINGS
            .iter()
            .enumerate()
            .map(|(i, &(r, fill, edge))| Prim::Plate {
                id: format!("agent-halo-{i}"),
                rect: nova_core::Rect::new(pos.0 - r, pos.1 - r, 2.0 * r, 2.0 * r),
                style: PlateStyle { ring: from.with_alpha(edge * alpha), ..PlateStyle::fill(r, from.with_alpha(fill * alpha), to.with_alpha(fill * alpha)) },
            })
            .collect()
    }

    #[test]
    fn halo_from_agent_pointer() {
        // On NovaOS the agent's gesture ends 200 ms after it starts; the
        // frame goes 300 ms later with 1200 ms of the halo left, and comes
        // to the Mac, whose clock has nothing to do with the server's.
        let t0 = Instant::now();
        let mut novaos = Halo::default();
        novaos.start(t0);
        let ended = t0 + ms(200);
        novaos.stop(ended);
        let sent = ended + ms(300);
        let came = t0 + ms(20_000);
        let pos = (640.5, 400.0);
        let mut h = AgentHalo::default();
        h.take(Some(told(7, pos, 300, 1200)), came);
        for (d, want) in [(0, 1.0), (350, 1.0), (700, 1.0), (950, 0.25), (1100, 0.04), (1200, 0.0), (1500, 0.0)] {
            let (here, there) = (h.alpha(came + ms(d)), novaos.alpha(sent + ms(d)));
            assert!(near(here, want), "{d} ms after it came: {here} here, {want} by the fade");
            assert!(near(here, there), "{d} ms after it came: {here} here, {there} on NovaOS");
            let drawn = if want > 0.0 { Some(pos) } else { None };
            assert_eq!(h.pointer(came + ms(d)), drawn, "{d} ms: the agent's pointer shows with its halo");
        }
    }

    #[test]
    fn halo_same_event_does_not_restart() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        h.take(Some(told(3, (10.0, 10.0), 300, 1200)), came);
        // Later frames carry the same pointer as it was sent: the fade goes on.
        h.take(Some(told(3, (10.0, 10.0), 300, 1200)), came + ms(500));
        assert!(near(h.alpha(came + ms(950)), 0.25), "halfway through the fade from when it first came: {}", h.alpha(came + ms(950)));
        // The same event somewhere else moves the pointer, not the fade.
        h.take(Some(told(3, (50.0, 20.0), 300, 1200)), came + ms(600));
        assert_eq!(h.pointer(came + ms(600)), Some((50.0, 20.0)), "the pointer where the last frame says");
        assert!(near(h.alpha(came + ms(950)), 0.25), "and still the same fade: {}", h.alpha(came + ms(950)));
        assert_eq!(h.alpha(came + ms(1200)), 0.0, "gone when it said");
    }

    #[test]
    fn halo_holds_while_the_agent_drives() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        h.take(Some(told(1, (5.0, 6.0), 0, u32::MAX)), came);
        let later = came + ms(60_000);
        assert_eq!(h.alpha(later), 1.0, "full for as long as the agent drives");
        assert_eq!(h.pointer(later), Some((5.0, 6.0)));
        assert!(!h.fading(later), "no frames while it holds");
        assert_eq!(h.next(later), None, "and nothing to wake for");
        // The gesture ends: a new event, all of the halo's time left.
        h.take(Some(told(2, (5.0, 6.0), 0, 1500)), later);
        assert_eq!(h.alpha(later + ms(999)), 1.0, "it holds a second");
        assert!(near(h.alpha(later + ms(1250)), 0.25), "then fades: {}", h.alpha(later + ms(1250)));
        // Another gesture before it is gone: full again.
        h.take(Some(told(3, (5.0, 6.0), 0, u32::MAX)), later + ms(1250));
        assert_eq!(h.alpha(later + ms(1300)), 1.0, "a new gesture lights it again");
        assert!(!h.fading(later + ms(1300)));
    }

    #[test]
    fn halo_wakes_for_its_fade_only() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        h.take(Some(told(1, (0.0, 0.0), 0, 1500)), came);
        assert!(!h.fading(came + ms(100)), "holding: no frames");
        assert_eq!(h.next(came + ms(100)), Some(came + ms(1000)), "wake when it starts to fade");
        assert!(h.fading(came + ms(1100)), "a frame per vblank while it fades");
        assert_eq!(h.next(came + ms(1100)), Some(came + ms(1500)), "and when it is gone");
        assert!(!h.fading(came + ms(1600)));
        assert_eq!(h.next(came + ms(1600)), None, "nothing after");
        // Told with less than the fade left (a frame that waited): it fades at once.
        let mut late = AgentHalo::default();
        late.take(Some(told(1, (0.0, 0.0), 1250, 250)), came);
        assert!(late.fading(came), "halfway through the fade when it comes");
        assert!(near(late.alpha(came), 0.25), "{}", late.alpha(came));
    }

    #[test]
    fn halo_prims_are_the_compositors_rings() {
        let came = Instant::now();
        let pos = (100.0, 80.0);
        let mut h = AgentHalo::default();
        h.take(Some(told(1, pos, 0, 1500)), came);
        assert_eq!(h.prims(came, VIOLET), rings(pos, 1.0, VIOLET), "full strength: the compositor's rings round the agent's pointer");
        let now = came + ms(1250);
        let a = h.alpha(now);
        assert!(a > 0.0 && a < 1.0, "midway through the fade: {a}");
        assert_eq!(h.prims(now, VIOLET), rings(pos, a, VIOLET), "fading: the same rings at its strength");
        assert_eq!(h.prims(came + ms(1500), VIOLET), Vec::<Prim>::new(), "gone: nothing drawn");
    }

    #[test]
    fn halo_gone_with_no_agent_pointer() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        assert_eq!((h.alpha(came), h.pointer(came), h.next(came)), (0.0, None, None), "no agent, no halo");
        h.take(Some(told(1, (1.0, 2.0), 0, u32::MAX)), came);
        assert_eq!(h.alpha(came), 1.0);
        h.take(None, came + ms(16));
        assert_eq!(h.alpha(came + ms(16)), 0.0, "a frame without the agent's pointer: it is gone");
        assert_eq!(h.pointer(came + ms(16)), None);
        assert!(h.prims(came + ms(16), VIOLET).is_empty());
        assert!(!h.fading(came + ms(16)));
        // The same event coming back after it was gone shows it again.
        h.take(Some(told(1, (1.0, 2.0), 0, u32::MAX)), came + ms(32));
        assert_eq!(h.alpha(came + ms(32)), 1.0, "told again, shown again");
    }

    #[test]
    fn halo_off_the_numbers_shows_nothing() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        h.take(Some(told(1, (1.0, 2.0), 0, u32::MAX)), came);
        assert_eq!(h.pointer(came), Some((1.0, 2.0)));
        // A pointer at no place (a broken server) is not drawn at all.
        h.take(Some(told(2, (f32::NAN, 2.0), 0, u32::MAX)), came);
        assert_eq!((h.alpha(came), h.pointer(came)), (0.0, None), "no place: no pointer and no halo");
        assert!(h.prims(came, VIOLET).is_empty());
        // Told when nothing is left: gone at once.
        h.take(Some(told(3, (1.0, 2.0), 1500, 0)), came);
        assert_eq!((h.alpha(came), h.pointer(came)), (0.0, None), "nothing left: nothing to draw");
    }

    // T31c: the server sends every frame while the halo fades, each with
    // the same event and its time as it is then (`ago_ms` up, `left_ms`
    // down). The client runs the shared fade (`nova_shell_live::halo::Halo`)
    // from the event: a frame told again does not take its time off twice.

    /// The pointer told for event `event`, `ago` ms (motion time) after the
    /// gesture's end, as `agent/hands/halo.rs` (`Told::pointer`) tells it.
    fn after_end(event: u32, pos: (f32, f32), ago: u32) -> AgentPointer {
        told(event, pos, ago, 1500u32.saturating_sub(ago))
    }

    #[test]
    fn t31c_the_same_event_told_again_with_less_left_fades_on_time() {
        let came = Instant::now();
        let pos = (200.0, 120.0);
        let mut h = AgentHalo::default();
        // The gesture's end comes at once, then a frame per refresh while it
        // holds (a window moved) and while it fades (the server's vblank).
        h.take(Some(after_end(9, pos, 0)), came);
        for at in [16, 300, 700, 999, 1016, 1100, 1250, 1400] {
            h.take(Some(after_end(9, pos, at)), came + ms(u64::from(at)));
            let now = came + ms(u64::from(at));
            let want = halo::strength(ms(1500 - u64::from(at)));
            assert!(near(h.alpha(now), want), "{at} ms after the end, told again: {} here, {want} by the fade", h.alpha(now));
        }
        assert!(near(h.alpha(came + ms(1450)), halo::strength(ms(50))), "still fading at 1450 ms: {}", h.alpha(came + ms(1450)));
        assert_eq!(h.alpha(came + ms(1500)), 0.0, "gone when the server's is");
        assert_eq!(h.pointer(came + ms(1500)), None);
    }

    #[test]
    fn t31c_a_frame_while_it_holds_does_not_cut_the_hold() {
        let came = Instant::now();
        let mut h = AgentHalo::default();
        h.take(Some(after_end(4, (1.0, 1.0), 0)), came);
        // One frame half a second in (the user moved a window meanwhile).
        h.take(Some(after_end(4, (1.0, 1.0), 500)), came + ms(500));
        assert_eq!(h.alpha(came + ms(999)), 1.0, "it holds its whole second");
        assert!(!h.fading(came + ms(999)), "no frames while it holds");
        assert_eq!(h.next(came + ms(600)), Some(came + ms(1000)), "it starts to fade a second after the end, not half a second");
        assert!(h.fading(came + ms(1100)));
        assert!(near(h.alpha(came + ms(1250)), 0.25), "halfway through the fade: {}", h.alpha(came + ms(1250)));
        assert_eq!(h.next(came + ms(1100)), Some(came + ms(1500)), "and gone at the end of its fade");
        assert_eq!(h.alpha(came + ms(1500)), 0.0);
    }

    #[test]
    fn t31c_the_mac_runs_the_shared_halo() {
        let code = include_str!("cursor.rs");
        let code = code.split("#[cfg(test)]").next().unwrap_or(code);
        let from = code.find("pub struct AgentHalo").expect("struct AgentHalo in cursor.rs");
        let body = &code[from..from + code[from..].find("\n}\n").expect("its end")];
        assert!(
            body.replace("AgentHalo", "").contains("Halo"),
            "AgentHalo keeps the shared nova_shell_live::halo::Halo (as the compositor's `Told`), not a fade of its own:\n{body}"
        );
    }

    /// Marks the copy of this test binary that runs [`slowed_on_both_sides`] slowed.
    const SLOWED: &str = "NOVA_CURSOR_TEST_SLOWED";

    /// With motion slowed on both sides (`NOVA_SLOW_MOTION`, read once a
    /// process, so in a copy of this binary): the Mac's halo holds and fades
    /// as long, in wall time, as NovaOS's.
    #[test]
    fn t31c_slowed_motion_lasts_as_long_on_both_sides() {
        if std::env::var_os(SLOWED).is_some() {
            return slowed_on_both_sides();
        }
        let exe = std::env::current_exe().expect("the path of this test binary");
        let args = ["cursor::tests::t31c_slowed_motion_lasts_as_long_on_both_sides", "--exact", "--nocapture", "--test-threads=1"];
        let run = std::process::Command::new(exe).args(args).env(nova_anim::clock::VAR, "4").env(SLOWED, "1").output().expect("this test binary runs");
        let (stdout, stderr) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success() && stdout.contains("ok. 1 passed"), "{}=4: {}\n{stdout}\n{stderr}", nova_anim::clock::VAR, run.status);
    }

    fn slowed_on_both_sides() {
        use nova_anim::clock::{slowdown, span, stretch};
        use nova_shell_live::halo::{HOLD, FADE};
        assert_eq!(slowdown(), 4.0, "this copy runs with motion four times slower");
        let millis = |d: Duration| u32::try_from(d.as_millis()).unwrap_or(u32::MAX);
        // NovaOS: the gesture ends; its frames go 300 ms (wall) later and on,
        // telling the halo's time in motion time, as `Told::pointer` does.
        let t0 = Instant::now();
        let mut novaos = Halo::default();
        novaos.start(t0);
        let ended = t0 + ms(200);
        novaos.stop(ended);
        // None once it is gone: the frame tells no pointer then.
        let tell = |sent: Instant| novaos.left(sent).map(|left| told(5, (30.0, 40.0), millis(span(sent - ended)), millis(left)));
        let sent = ended + ms(300);
        let came = t0 + ms(50_000);
        let mut h = AgentHalo::default();
        h.take(tell(sent), came);
        // Asked now: once NovaOS's halo is gone the Mac forgets it too.
        let early = h.next(came).map(|t| t - came);
        let whole = stretch(HOLD + FADE);
        assert_eq!(whole, ms(6000), "slowed four times the halo lasts six seconds of wall time");
        let mut d = Duration::ZERO;
        while d <= whole + ms(500) {
            // And a frame each 250 ms of wall time, the same event told again.
            if !d.is_zero() && d.as_millis().is_multiple_of(250) {
                h.take(tell(sent + d), came + d);
            }
            let (here, there) = (h.alpha(came + d), novaos.alpha(sent + d));
            assert!(near(here, there), "{} ms (wall) after it came: {here} on the Mac, {there} on NovaOS", d.as_millis());
            d += ms(50);
        }
        let fade_at = ended + stretch(HOLD);
        assert_eq!(novaos.next_change(sent), Some(fade_at), "NovaOS starts to fade a slowed second after the end");
        // Within a millisecond: the frame tells whole milliseconds.
        let early = early.expect("the Mac knows when it starts to fade");
        let want = fade_at - sent;
        assert!(early.abs_diff(want) <= ms(1), "the Mac starts to fade when NovaOS does: {early:?} against {want:?}");
    }
}
