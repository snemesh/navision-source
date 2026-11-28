// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The halo: a soft violet ring around the pointer while the agent drives
//! it, held a moment after and then faded out, so the user always sees
//! whose hand is on the mouse. It is drawn with the pointer (never into
//! screenshots) and redrawn only while it changes: at the vblank while it
//! fades, not at all while it holds. Round one of NovaOS's own pointers it
//! is one bitmap with it, the cursor plane's ([`pointer_in_halo`]): moving
//! the agent's pointer then redraws nothing; round a client's cursor
//! surface it is plates in the picture under it ([`elements`]).

use crate::{
    render::{cursor::Pointed, Chrome, NovaElement},
    state::NovaState,
};
use nova_render::{
    full_src,
    halo::{halo_hotspot, HaloLook, HALO_SIDE},
    Pointer,
};
use smithay::{
    backend::renderer::element::{memory::MemoryRenderBufferRenderElement, Kind},
    input::pointer::CursorImageStatus,
    utils::{Logical, Point},
};
use nova_core::{OutputId, Rect};
use nova_render::PlateStyle;
use nova_shell_ui::Prim;
use smithay::backend::renderer::gles::GlesRenderer;
use std::time::{Duration, Instant};

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// a client that asks for `halo` draws the halo round the agent's pointer
/// itself, from `Frame::agent_pointer` ([`Told::pointer`]), on the same numbers.
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "halo" };

// The halo's state, numbers and rings are shared with Remote Navision's
// client, which runs the same fade on its own clock (`nova_shell_live::halo`).
pub use nova_shell_live::halo::Halo;
use nova_shell_live::halo::RINGS;

/// The halo's strength drawn here with GL at `alpha`: none where the
/// client draws it itself (`client`: it asks for `Draws::halo`); as it
/// was for every other.
pub(crate) fn gl_alpha(alpha: f32, client: bool) -> f32 {
    if client {
        0.0
    } else {
        alpha
    }
}

/// The halo with its events counted, as the client that draws it is told
/// it (`Frame::agent_pointer`): one more event at a gesture's start and at
/// its end.
#[derive(Debug, Default)]
pub struct Told {
    halo: Halo,
    /// The last event's number, 0 before the first.
    event: u32,
    /// When the last event was.
    at: Option<Instant>,
}

impl Told {
    /// [`Halo::start`]; a gesture that was not running is an event.
    pub fn start(&mut self, now: Instant) -> bool {
        if !self.driving(now) {
            self.event(now);
        }
        self.halo.start(now)
    }

    /// [`Halo::stop`]; an event if a gesture ran.
    pub fn stop(&mut self, now: Instant) {
        if self.driving(now) {
            self.event(now);
        }
        self.halo.stop(now)
    }

    /// [`Halo::faded`].
    pub fn faded(&mut self, now: Instant) -> bool {
        self.halo.faded(now)
    }

    pub fn halo(&self) -> &Halo {
        &self.halo
    }

    fn driving(&self, now: Instant) -> bool {
        self.halo.left(now) == Some(Duration::MAX)
    }

    fn event(&mut self, now: Instant) {
        self.event = self.event.wrapping_add(1);
        self.at = Some(now);
    }

    /// The agent's pointer at `pos` (on the screen) as the client is told
    /// it at `now`: the last event by its number, how long ago it was
    /// (motion time), how long the halo has left (`u32::MAX` while the
    /// agent drives); none once it is gone.
    pub fn pointer(&self, pos: (f32, f32), now: Instant) -> Option<HaloAt> {
        let left = self.halo.left(now)?;
        let ms = |d: Duration| u32::try_from(d.as_millis()).unwrap_or(u32::MAX);
        let ago = self.at.map_or(Duration::ZERO, |at| nova_anim::clock::ago(at, now));
        Some(HaloAt { pos, event: self.event, ago_ms: ms(ago), left_ms: ms(left) })
    }
}

/// The agent's pointer as the client is told it, field for field
/// `Frame::agent_pointer`'s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HaloAt {
    pub pos: (f32, f32),
    pub event: u32,
    pub ago_ms: u32,
    pub left_ms: u32,
}

/// The halo is drawn into the picture now: round a client's cursor
/// surface (round NovaOS's own pointers it is the plane's, [`pointer_in_halo`]).
pub fn shown(state: &NovaState) -> bool {
    gl_alpha(state.agent.halo().alpha(Instant::now()), state.client_draws_halo()) > 0.0 && !in_plane(state)
}

/// The pointer is one of NovaOS's own: the halo goes into its bitmap.
fn in_plane(state: &NovaState) -> bool {
    !matches!(crate::render::cursor::Pointed::now(state).image, CursorImageStatus::Surface(_)) || state.shot_crosshair()
}

/// One of NovaOS's pointers `pointed` inside the halo, as one element of
/// kind `Cursor` for the cursor plane, its hotspot where the pointer is
/// (`origin`: the output's top left on the desktop); `None` while there is
/// no halo or the pointer is a client's surface.
pub fn pointer_in_halo(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, pointed: &Pointed, origin: (f64, f64), scale: f64) -> Option<NovaElement> {
    let alpha = gl_alpha(state.agent.halo().alpha(Instant::now()), state.client_draws_halo());
    let pointer = match &pointed.image {
        _ if pointed.crosshair => Pointer::Crosshair,
        CursorImageStatus::Named(icon) => crate::render::cursor::drawn(*icon),
        CursorImageStatus::Hidden | CursorImageStatus::Surface(_) => return None,
    };
    if alpha <= 0.0 {
        return None;
    }
    let [from, to] = state.shell.theme().accent.focus_on;
    let look = HaloLook { from, to, step: HaloLook::step_of(alpha) };
    let (buf, side) = chrome.icons.pointer_in_halo(pointer, scale, &look);
    let (hx, hy) = halo_hotspot();
    let pos = pointed.pos - Point::<f64, Logical>::from(origin);
    // On a whole pixel, as the plane is (see `render::cursor::named`).
    let at = Point::<f64, Logical>::from((pos.x - hx as f64, pos.y - hy as f64)).to_physical(scale).to_i32_round::<i32>().to_f64();
    let s = HALO_SIDE.round() as i32;
    MemoryRenderBufferRenderElement::from_buffer(renderer, at, &buf, None, Some(full_src((side as i32, side as i32))), Some((s, s).into()), Kind::Cursor).ok().map(Into::into)
}

/// The halo's elements on `output`, first = topmost: under the pointer.
pub fn elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> Vec<NovaElement> {
    let alpha = gl_alpha(state.agent.halo().alpha(Instant::now()), state.client_draws_halo());
    if alpha <= 0.0 || in_plane(state) {
        return Vec::new();
    }
    let screen = state.wm.screen(output);
    let p = state.input.pointer_pos();
    let (x, y) = (p.x as f32 - screen.x, p.y as f32 - screen.y);
    let [from, to] = state.shell.theme().accent.focus_on;
    let prims: Vec<Prim> = RINGS
        .iter()
        .enumerate()
        .map(|(i, &(r, fill, edge))| Prim::Plate {
            id: format!("agent-halo-{i}"),
            rect: Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
            style: PlateStyle { ring: from.with_alpha(edge * alpha), ..PlateStyle::fill(r, from.with_alpha(fill * alpha), to.with_alpha(fill * alpha)) },
        })
        .collect();
    let mut out: Vec<NovaElement> = Vec::new();
    chrome.draw(renderer, &prims, scale, &mut out, &mut |_, _, _, _| {});
    out.reverse();
    out
}

// The tests' numbers of the hold and the fade.
#[cfg(test)]
use nova_shell_live::halo::{FADE, HOLD};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_then_fades_then_goes() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut h = Halo::default();
        assert_eq!(h.alpha(t0), 0.0);
        assert!(h.start(t0), "it shows up");
        assert!(!h.start(t0), "already shown");
        assert_eq!(h.alpha(t0 + ms(5000)), 1.0, "full while driving");
        assert_eq!(h.next_change(t0), None, "nothing to wake for while driving");
        h.stop(t0);
        assert_eq!(h.alpha(t0 + ms(999)), 1.0);
        assert!(!h.fading(t0 + ms(500)));
        assert_eq!(h.next_change(t0 + ms(500)), Some(t0 + HOLD));
        assert!(h.fading(t0 + ms(1200)));
        let mid = h.alpha(t0 + ms(1250));
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        assert_eq!(h.next_change(t0 + ms(1250)), Some(t0 + HOLD + FADE));
        assert!(!h.faded(t0 + ms(1400)));
        assert!(h.faded(t0 + ms(1500)));
        assert!(!h.faded(t0 + ms(1600)), "once");
        assert_eq!(h.alpha(t0 + ms(1500)), 0.0);
    }

    // T31: the halo's numbers and fade are shared with Remote Navision's
    // client (`nova_shell_live::halo`), which runs the same fade on its
    // own clock; on NovaOS it looks as it did.

    #[test]
    fn the_compositor_steps_the_shared_halo() {
        use std::any::{type_name, TypeId};
        assert_eq!(
            TypeId::of::<Halo>(),
            TypeId::of::<nova_shell_live::halo::Halo>(),
            "the agent's halo is {}, not the one the client runs ({})",
            type_name::<Halo>(),
            type_name::<nova_shell_live::halo::Halo>()
        );
    }

    #[test]
    fn the_numbers_and_rings_are_the_shared_ones() {
        assert_eq!((HOLD, FADE), (nova_shell_live::halo::HOLD, nova_shell_live::halo::FADE));
        assert_eq!(RINGS, nova_shell_live::halo::RINGS, "the plates round a client's pointer");
        assert_eq!(nova_render::halo::HALO_RINGS, nova_shell_live::halo::RINGS, "and the bitmap of the cursor plane");
    }

    #[test]
    fn the_fade_on_novaos_is_as_before() {
        // Full for a second after the gesture, then `(1 − x)²` over half a second.
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut h = Halo::default();
        h.start(t0);
        h.stop(t0);
        for (at, want) in [(0, 1.0), (999, 1.0), (1000, 1.0), (1100, 0.64), (1250, 0.25), (1400, 0.04), (1500, 0.0), (3000, 0.0)] {
            let a = h.alpha(t0 + ms(at));
            assert!((a - want).abs() < 1e-4, "{at} ms after the gesture: {a}, before {want}");
        }
    }

    // T51: a client that asks for `Draws::halo` draws the halo itself from
    // `Frame::agent_pointer` (its pointer, the event by its number, how
    // long ago it was, how long it has left); the compositor then draws
    // none for it with GL. An older client sees it as before.

    #[test]
    fn the_halo_is_the_clients_by_draws_halo() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "halo" }, "the agent's halo is the client's, by Draws::halo");
    }

    #[test]
    fn agent_pointer_with_ago() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut h = Told::default();
        assert_eq!(h.pointer((10.0, 20.0), t0), None, "no gesture yet: no pointer");
        h.start(t0);
        let driving = h.pointer((10.0, 20.0), t0).expect("the agent drives: its pointer");
        assert_eq!((driving.pos, driving.ago_ms, driving.left_ms), ((10.0, 20.0), 0, u32::MAX), "full until the next event");
        let on = h.pointer((40.0, 50.0), t0 + ms(300)).expect("still driving");
        assert_eq!(on, HaloAt { pos: (40.0, 50.0), event: driving.event, ago_ms: 300, left_ms: u32::MAX }, "the same event, 300 ms ago");
        h.stop(t0 + ms(300));
        let held = h.pointer((40.0, 50.0), t0 + ms(500)).expect("held after the gesture");
        assert!(held.event > driving.event, "the gesture's end is an event: {} after {}", held.event, driving.event);
        assert_eq!((held.ago_ms, held.left_ms), (200, 1300), "200 ms after the end, 1300 ms left of the hold and the fade");
        let fading = h.pointer((40.0, 50.0), t0 + ms(300 + 1250)).expect("fading");
        assert_eq!((fading.event, fading.ago_ms, fading.left_ms), (held.event, 1250, 250));
        assert_eq!(h.pointer((40.0, 50.0), t0 + ms(300 + 1500)), None, "gone: no pointer");
        h.start(t0 + ms(2000));
        let again = h.pointer((1.0, 2.0), t0 + ms(2000)).expect("a new gesture");
        assert!(again.event > held.event, "a new gesture is a new event");
        assert_eq!((again.ago_ms, again.left_ms), (0, u32::MAX));
    }

    #[test]
    fn a_gesture_that_did_not_end_is_no_event() {
        let t0 = Instant::now();
        let mut h = Told::default();
        h.stop(t0);
        assert_eq!(h.pointer((0.0, 0.0), t0), None, "an end without a gesture: nothing");
    }

    /// This file before its tests.
    fn code() -> &'static str {
        let text = include_str!("halo.rs");
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    /// The body of `fn name` in this file.
    fn body(name: &str) -> &'static str {
        let code = code();
        let from = code.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name} is not in halo.rs"));
        let rest = &code[from..];
        let end = rest.find("\n}\n").map_or(rest.len(), |e| e + 3);
        &rest[..end]
    }

    #[test]
    fn no_gl_halo_for_client() {
        assert_eq!(gl_alpha(0.7, true), 0.0, "the client draws the halo itself: none drawn here for it");
        assert_eq!(gl_alpha(0.7, false), 0.7, "an older client (and NovaOS's own screens): as before");
        for name in ["shown", "pointer_in_halo", "elements"] {
            assert!(body(name).contains("gl_alpha("), "fn {name}: the halo's strength drawn with GL is gl_alpha's, so none goes to a client that draws it");
        }
    }

    // T51b(1): a client that draws the halo runs its fade itself (from the
    // event it is told), and the compositor draws none of it for it with GL
    // (`gl_alpha`). Its frames then differ only in the halo's time, which is
    // not sent again (`backend/remote/scene.rs`), so the compositor does not
    // wake each vblank for the fade, nor move the cursor for it: no frame of
    // the 500 ms fade is laid out for such a client.

    /// `agent/hands/mod.rs` before its tests.
    fn hands() -> &'static str {
        let text = include_str!("mod.rs");
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    /// The statement of `code` round its `at`th byte: from the line it is on
    /// to the next `{` or `;`.
    fn statement(code: &str, at: usize) -> &str {
        let from = code[..at].rfind('\n').map_or(0, |n| n + 1);
        let end = code[at..].find(['{', ';']).map_or(code.len(), |e| at + e);
        &code[from..end]
    }

    #[test]
    fn t51b_no_vblank_for_a_fade_the_client_runs() {
        let code = hands();
        let fades: Vec<usize> = code.match_indices(".fading(").map(|(at, _)| at).collect();
        assert!(!fades.is_empty(), "agent/hands/mod.rs decides by the halo's fade (a frame per vblank, the cursor moved)");
        for at in fades {
            let decision = statement(code, at);
            assert!(
                decision.contains("client_draws_halo"),
                "agent/hands/mod.rs: the halo's fade wakes the compositor (vblank, move_cursor) only where it draws it, \
                 not for a client that fades it itself (`client_draws_halo`):\n{decision}"
            );
        }
    }
}
