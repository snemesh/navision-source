// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rule of rest (T57, test-writer): while NovaOS is shown remotely,
//! a program draws what moves at rest and puts a hint, and the Mac moves
//! it on its own clock. A remote frame therefore holds no button pressed,
//! no segment's plate on its way, no view stretched past an edge
//! (`over ≠ 0`) and no frame of a transition (a Settings page turning, the
//! launcher's wave, a plate dissolving); and every glass the Mac may
//! press ([`Hint::Press`]) is one the program's own path ([`crate::press::Buttons`])
//! presses at the same place, so that both look the same.
//!
//! [`super::Frames::remote`] draws the window as `nova-app`'s scene does
//! for a viewer that took every kind of hint (`client/scene.rs`: the
//! recording on with every kind taken, the keyed scrollers whose hint was
//! put left to the viewer); the checks below compare its frames.

use super::{print, Frames};
use crate::{App, Cx, Event, Mods, Prim, ScrollSource};
use nova_anim::RectF;
use nova_paint::hint::{self, Hint, HintKind};
use std::collections::HashSet;

/// Where a held button is let go so that it does not act: outside the window.
pub const AWAY: (f32, f32) = (-100.0, -100.0);

/// Every kind of hint taken, a bit each ([`HintKind::ALL`]).
pub fn every_kind() -> u32 {
    (1u32 << HintKind::ALL.len()) - 1
}

/// `draw` with the recording on and every kind of hint taken, the viewer
/// scrolling nothing: for a window drawn without [`Frames`].
pub fn remotely<R>(draw: impl FnOnce() -> R) -> (R, Vec<Hint>) {
    hint::record_taking(every_kind(), draw)
}

/// One remote frame (see the module): the hints it put, those of
/// scrollers it did not lay out left out; the keys of its `Scroll` hints
/// join `hinted`, which the viewer scrolls from the next frame on.
pub(super) fn drawn(hinted: &mut HashSet<String>, height: f32, draw: impl FnOnce()) -> Vec<Hint> {
    let keys = hinted.clone();
    let (((), viewed), hints) = remotely(|| crate::scroll::moved_by_viewer(height, keys, Default::default(), draw));
    let hints: Vec<Hint> = hints.into_iter().filter(|h| !matches!(h, Hint::Scroll { key, .. } if !viewed.worked.contains(key))).collect();
    for h in &hints {
        if let Hint::Scroll { key, .. } = h {
            hinted.insert(key.clone());
        }
    }
    hints
}

/// The glass buttons the Mac may press, by id and rect, in the order put.
pub fn presses(hints: &[Hint]) -> Vec<(String, RectF)> {
    hints.iter().filter_map(|h| if let Hint::Press { id, rect, .. } = h { Some((id.clone(), *rect)) } else { None }).collect()
}

fn within(a: &RectF, b: &RectF) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

fn centre(r: &RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// A prim's debug text, cut to a line.
fn shown(p: &Prim) -> String {
    let s = format!("{p:?}");
    if s.chars().count() > 240 {
        format!("{}…", s.chars().take(240).collect::<String>())
    } else {
        s
    }
}

/// `got` is the frame `rest`, prim for prim; else panics saying `what`,
/// the counts and the first prim apart.
pub fn assert_rest(what: &str, got: &[Prim], rest: &[Prim]) {
    if print(got) == print(rest) {
        return;
    }
    let k = got.iter().zip(rest).position(|(a, b)| print(std::slice::from_ref(a)) != print(std::slice::from_ref(b)));
    let at = match k {
        Some(k) => format!("first apart at {k}: {} vs at rest {}", shown(&got[k]), shown(&rest[k])),
        None => format!("one ends first: {} prims vs {} at rest", got.len(), rest.len()),
    };
    // What else moved: the named prims of the one frame that the other has not as they are.
    let named = |p: &Prim| match p {
        Prim::Plate { id, .. } | Prim::Shadow { id, .. } | Prim::Backdrop { id, .. } | Prim::Wallpaper { id, .. } => Some(id.clone()),
        Prim::Text { text, .. } => Some(format!("«{text}»")),
        _ => None,
    };
    let prints: HashSet<String> = rest.iter().map(|p| print(std::slice::from_ref(p))).collect();
    let mut moved: Vec<String> = Vec::new();
    for p in got.iter().filter(|p| !prints.contains(&print(std::slice::from_ref(p)))) {
        match named(p) {
            Some(n) if !moved.contains(&n) => moved.push(n),
            _ => {}
        }
    }
    let more = if moved.len() > 12 { format!(", and {} more", moved.len() - 12) } else { String::new() };
    moved.truncate(12);
    panic!("{what}: the remote frame is not at rest ({} prims, {} at rest); {at}; not as at rest: {}{more}", got.len(), rest.len(), moved.join(", "));
}

/// The glass of `prims` whose id begins with `id` (a plate, its shadows,
/// its lens, a plate dissolving from it).
pub fn glass_of(prims: &[Prim], id: &str) -> Vec<Prim> {
    let named = |p: &Prim| matches!(p, Prim::Plate { id: i, .. } | Prim::Shadow { id: i, .. } | Prim::Backdrop { id: i, .. } if i.starts_with(id));
    glass(prims).into_iter().filter(named).collect()
}

/// The ids of the plates the Mac slides itself ([`Hint::Segment`]).
pub fn segments(hints: &[Hint]) -> Vec<String> {
    hints.iter().filter_map(|h| if let Hint::Segment { id, .. } = h { Some(id.clone()) } else { None }).collect()
}

/// The glass of `prims`: plates, their shadows and lenses.
pub fn glass(prims: &[Prim]) -> Vec<Prim> {
    prims.iter().filter(|p| matches!(p, Prim::Plate { .. } | Prim::Shadow { .. } | Prim::Backdrop { .. })).cloned().collect()
}

/// The `Press` hints of `prims` (the frame that put `hints`) the Mac can
/// hit, as it picks (T45): at the centre of the hint's rect, inside the
/// window, the topmost plate, lens or picture there (within the `Clip` it
/// is drawn in) is the hint's own plate. One under a sheet is not.
fn hittable(prims: &[Prim], hints: &[Hint], size: (f32, f32)) -> Vec<(String, RectF)> {
    let window = RectF::new(0.0, 0.0, size.0, size.1);
    let top = |at: (f32, f32)| {
        let mut clip: Option<RectF> = None;
        let mut found: Option<&Prim> = None;
        for p in prims {
            let rect = match p {
                Prim::Clip(c) => {
                    clip = *c;
                    continue;
                }
                Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Bitmap { rect, .. } => rect,
                _ => continue,
            };
            // A picture wholly on a button does not cover it.
            let on_it = matches!((p, found), (Prim::Bitmap { .. }, Some(Prim::Plate { rect: b, .. })) if within(rect, b));
            if rect.contains(at) && clip.is_none_or(|k| k.contains(at)) && !on_it {
                found = Some(p);
            }
        }
        found
    };
    presses(hints)
        .into_iter()
        .filter(|(id, rect)| {
            let at = centre(rect);
            window.contains(at) && matches!(top(at), Some(Prim::Plate { id: i, rect: r, .. }) if i == id && r == rect)
        })
        .collect()
}

impl Frames {
    /// The hints the last remote frame put (none while [`Self::remote`] is off).
    pub fn hints(&self) -> &[Hint] {
        &self.hints
    }

    /// The pointer moved to `pos`, no button down.
    pub fn point(&mut self, app: &mut dyn App, pos: (f32, f32)) {
        app.event(&mut Cx::default(), Event::Motion { pos, mods: Mods::default() });
    }

    /// Remotely, the left button held at `pos` (the pointer on it before,
    /// so that its hover is no change): the Mac can press what is there
    /// (a `Press` hint's rect holds `pos`), and the frames 16 and 300 ms
    /// on draw every glass as before the press. Let go [`AWAY`].
    pub fn assert_press_rests(&mut self, app: &mut dyn App, pos: (f32, f32), what: &str) {
        assert!(self.remote, "{what}: frames are not remote");
        self.point(app, pos);
        let before = self.settled(app);
        let ids: Vec<String> = presses(&self.hints).into_iter().map(|(id, _)| id).collect();
        let covered = presses(&self.hints).iter().any(|(_, r)| r.contains(pos));
        assert!(covered, "{what}: no Hint::Press holds {pos:?}, so the Mac cannot press the button there; pressable: {ids:?}");
        self.hold(app, pos);
        for ms in [16, 300] {
            let got = self.frame(app, ms);
            assert_rest(&format!("{what}: the button at {pos:?} held {ms} ms, its glass"), &glass(&got), &glass(&before));
        }
        self.let_go(app, AWAY);
        self.settled(app);
    }

    /// Each glass the last remote frame let the Mac press (its plate seen)
    /// is pressed by the window's own path at the same place: locally, the
    /// left button held at its centre, 48 ms on its plate (same id, same
    /// rect) looks other than at rest. Each is let go [`AWAY`]. Gives how
    /// many were tried; the frames are remote again after.
    pub fn assert_presses_local(&mut self, app: &mut dyn App, last: &[Prim], what: &str) -> usize {
        assert!(self.remote, "{what}: frames are not remote");
        let tried = hittable(last, &self.hints, self.size);
        self.remote = false;
        let mut bad = Vec::new();
        let base = print(&self.settled(app));
        for (id, rect) in &tried {
            let at = centre(rect);
            self.point(app, at);
            let before = self.settled(app);
            self.hold(app, at);
            let after = self.frame(app, 48);
            let its = |p: &&Prim| matches!(p, Prim::Plate { id: i, rect: r, .. } if i == id && r == rect);
            let plate = |prims: &[Prim]| prims.iter().find(its).map(|p| print(std::slice::from_ref(p)));
            match (plate(&before), plate(&after)) {
                (Some(a), Some(b)) if a != b => {}
                (None, _) => bad.push(format!("«{id}»: no plate of it at {rect:?} drawn locally")),
                (_, None) => bad.push(format!("«{id}»: held at {at:?}, its plate left {rect:?}")),
                _ => bad.push(format!("«{id}» at {rect:?}: held at its centre, the window's own buttons do not press it")),
            }
            self.let_go(app, AWAY);
            if print(&self.settled(app)) != base {
                bad.push(format!("«{id}»: held at {at:?} and let go outside the window, the window changed (the press acted); the rest not tried"));
                break;
            }
        }
        self.remote = true;
        self.settled(app);
        assert!(bad.is_empty(), "{what}: {} of {} glasses the Mac presses are not pressed so here: {}", bad.len(), tried.len(), bad.join("; "));
        tried.len()
    }

    /// Remotely, at rest at an edge: fingers on the touchpad at `pos`
    /// pulling by `dy` past it (three moves 16 ms apart, still down) leave
    /// the frames 16 and 100 ms on as before: no view drawn past its edge
    /// (`over ≠ 0`), the Mac stretches it. They lift after.
    pub fn assert_no_stretch(&mut self, app: &mut dyn App, pos: (f32, f32), dy: f32, what: &str) {
        assert!(self.remote, "{what}: frames are not remote");
        self.point(app, pos);
        let before = self.settled(app);
        let finger = |app: &mut dyn App, dy: f32, time: u32, stop: bool| {
            let mods = Mods::default();
            app.event(&mut Cx::default(), Event::Scroll { pos, dx: 0.0, dy, mods, source: ScrollSource::Finger, time, stop });
        };
        for k in 0..3 {
            finger(app, dy / 3.0, 1000 + 16 * k, false);
        }
        for ms in [16, 100] {
            let got = self.frame(app, ms);
            assert_rest(&format!("{what}: {ms} ms after fingers pulled by {dy} past the edge at {pos:?}"), &got, &before);
        }
        finger(app, 0.0, 1150, true);
        self.settled(app);
    }
}
