// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer over the overlay: drags that make, move and resize the
//! selection, window mode's window under it, the panel's buttons, the
//! thumbnail.

use crate::frame::clock::Redraw;
use super::*;
use smithay::{backend::input::ButtonState, input::pointer::MotionEvent, utils::SERIAL_COUNTER};

use super::geometry::{contains, default_area};
use nova_shell_ui::shot::Released;

/// A press on the screen in area mode starts no selection here: a client
/// that draws the overlay (`drawn_there`) leads it under its own pointer,
/// so only the press of that client's pointer (`by_client`) is its; the
/// server's own mouse picks as without a client.
pub(super) fn client_leads_area(drawn_there: bool, by_client: bool) -> bool {
    drawn_there && by_client
}

impl NovaState {
    /// A button of a Remote Navision client's pointer, by the path a
    /// device's takes: a press of it on the screen is the client's to lead
    /// ([`client_leads_area`]) when it draws the overlay itself
    /// (`drawn_there`, which the backend knows).
    pub(crate) fn shot_client_button(&mut self, button: u32, pressed: ButtonState, time: u32, drawn_there: bool) {
        self.shot.by_client = true;
        self.shot.drawn_there = drawn_there;
        self.pointer_button(button, pressed, time);
        self.shot.by_client = false;
    }

    /// The overlay has the pointer: everywhere while the picker is open,
    /// over the thumbnail otherwise. Windows do not get it then.
    pub fn shot_has_pointer(&self, pos: Point<f64, Logical>) -> bool {
        self.shot.picker.is_some() || self.shot_hit(pos).is_some()
    }

    /// While the picker is open what the pointer was over stays as it was,
    /// as under macOS's ⇧⌘4: the windows hear nothing of it, so they stay
    /// hovered and a magnified dock stays magnified, and the screenshot has
    /// them so. A picked capture holds them until it is drawn, or until the
    /// pointer moves on (`pos` is elsewhere).
    pub(crate) fn shot_holds_hover(&self, pos: Point<f64, Logical>) -> bool {
        self.shot.picker.is_some() || (self.shot.held && self.input.pointed().is_at(pos))
    }

    /// The hold is over: the window that kept the pointer leaves it, so
    /// entering again it sets its cursor again, over the picker's.
    pub(super) fn shot_release_hover(&mut self) {
        self.shot.held = false;
        let Some(pointer) = self.seat.get_pointer() else { return };
        let time = self.start.elapsed().as_millis() as u32;
        let event = MotionEvent { location: self.input.pointer_pos(), serial: SERIAL_COUNTER.next_serial(), time };
        pointer.motion(self, None, &event);
        pointer.frame(self);
        self.repick_pointer();
    }

    /// The overlay's button under `pos`, as its output last drew it.
    pub(super) fn shot_hit(&self, pos: Point<f64, Logical>) -> Option<ShotHit> {
        self.shot_hit_at(pos).map(|(_, h, _)| h)
    }

    /// The overlay's button under `pos`, where it is and where `pos` is,
    /// in its output's coordinates.
    pub(super) fn shot_hit_at(&self, pos: Point<f64, Logical>) -> Option<(RectF, ShotHit, (f32, f32))> {
        if self.shot.picker.is_none() && self.shot.thumb.is_none() {
            return None;
        }
        let output = self.wm.desktop().output_at(pos.x, pos.y)?;
        let s = self.wm.screen(output);
        let (x, y) = (pos.x as f32 - s.x, pos.y as f32 - s.y);
        let hits = self.shot.hits.borrow();
        hits.get(&output)?.iter().find(|(r, _)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).map(|(r, h)| (*r, *h, (x, y)))
    }

    /// The pointer draws a crosshair while an area is picked (an arrow over the panel).
    pub fn shot_crosshair(&self) -> bool {
        self.shot.picker.as_ref().is_some_and(|p| p.mode == ShotMode::Area) && matches!(self.shot_hit(self.input.pointer_pos()), None | Some(ShotHit::Thumb))
    }

    /// The pointer moved: a dragged selection follows it, window mode finds
    /// the window under it, the thumbnail knows it is hovered.
    pub fn shot_motion(&mut self, pos: Point<f64, Logical>) {
        self.shot_press_follow(pos);
        let mut changed = false;
        if let Some(from) = self.shot.thumb_press {
            if (pos.x - from.0).abs().max((pos.y - from.1).abs()) >= super::drag::DRAG_START {
                self.shot_drag_start(pos);
            }
        }
        if self.shot.dragging.is_some() {
            // The ghost follows the pointer.
            self.frame.move_cursor();
        }
        let hit = self.shot_hit(pos);
        if self.shot.hot != hit {
            self.shot.hot = hit;
            changed = true;
        }
        let hover = hit.is_some_and(ShotHit::on_thumb);
        if let Some(t) = &mut self.shot.thumb {
            if t.hover != hover {
                t.hover = hover;
                if !hover {
                    // Off the thumbnail and its menu: the menu closes.
                    t.menu = false;
                    t.until = t.until.max(Instant::now() + THUMB_LINGER);
                }
                changed = true;
            }
        }
        let window = self.shot_window_at(pos);
        let screens: HashMap<OutputId, Rect> = self.wm.heads().iter().map(|h| (h.id, self.wm.screen(h.id))).collect();
        // A new selection stays on the output it was pressed on; one moved
        // or resized, on its own.
        let on = self.shot.picker.as_ref().and_then(|p| match p.drag? {
            Drag::New { from, .. } => self.wm.desktop().output_at(from.0, from.1),
            _ => p.area.map(|(o, _)| o),
        });
        if let Some(p) = &mut self.shot.picker {
            let window = window.filter(|_| p.mode == ShotMode::Window);
            if p.window != window {
                p.window = window;
                changed = true;
            }
            let area = match (&mut p.drag, on.and_then(|o| Some((o, screens.get(&o)?)))) {
                (Some(drag), Some((o, s))) => {
                    let next = drag.follow(p.area.map(|(_, r)| r), (pos.x, pos.y), *s);
                    // Not yet a drag: the selection stays where it is.
                    if matches!(drag, Drag::New { started: false, .. }) { p.area } else { next.map(|r| (o, r)) }
                }
                (Some(Drag::New { .. }), None) | (None, _) => p.area,
                (Some(_), None) => None,
            };
            if area != p.area {
                p.area = area;
                changed = true;
            }
        }
        // Picking an area, the loupe follows the pointer: its output's
        // pixels are read once, and every move shows others.
        if self.shot.picker.as_ref().is_some_and(|p| p.mode == ShotMode::Area) {
            self.shot_loupe_want();
            changed = true;
        }
        if changed {
            // Only the output under the pointer changed: its overlay is
            // drawn again over its last frame, like the pointer.
            self.frame.move_cursor();
            if !self.input.show_cursor() { self.frame.redraw(Redraw::Shot); }
        }
    }

    /// A button while the overlay has the pointer; whether it was used.
    pub fn shot_button(&mut self, button: u32, pressed: bool) -> bool {
        let pos = self.input.pointer_pos();
        if self.shot.picker.is_none() {
            return self.shot_thumb_button(button, pressed, pos);
        }
        if !pressed {
            if button == BTN_LEFT && !self.shot_release_button(pos) {
                self.shot_release();
            }
            return true;
        }
        if button == BTN_RIGHT && self.shot.picker.as_ref().is_some_and(|p| p.kind != ShotKind::Panel) {
            self.shot_close();
            return true;
        }
        if button != BTN_LEFT {
            return true;
        }
        match self.shot_hit(pos) {
            // Close and «Снять» act when let go over them.
            Some(h) if self.shot_press_button(h, pos) => {}
            Some(ShotHit::Mode(mode)) => self.shot_set_mode(mode, false),
            Some(ShotHit::Record(mode)) => self.shot_set_mode(mode, true),
            Some(ShotHit::Sound) => {
                let next = crate::screen::screencast::sound_of(&self.settings.screenshots().sound).next();
                self.settings.screenshots_mut().sound = crate::screen::screencast::sound_name(next);
                self.settings.save();
            }
            Some(ShotHit::Cursor) => {
                self.settings.screenshots_mut().cursor = !self.settings.screenshots().cursor;
                self.settings.save();
            }
            Some(ShotHit::Timer) => {
                let now = SHOT_TIMERS.iter().position(|&t| t == self.settings.screenshots().timer).unwrap_or(0);
                self.settings.screenshots_mut().timer = SHOT_TIMERS[(now + 1) % SHOT_TIMERS.len()];
                self.settings.save();
            }
            Some(ShotHit::Bar) => {}
            // The thumbnail is under the picker: a press there picks too.
            Some(h) if h.on_thumb() => self.shot_press(pos),
            None => self.shot_press(pos),
            Some(_) => {}
        }
        self.frame.redraw(Redraw::Shot);
        true
    }

    /// A press on the screen (not on the panel).
    pub(super) fn shot_press(&mut self, pos: Point<f64, Logical>) {
        let Some(p) = &self.shot.picker else { return };
        let Some(output) = self.wm.desktop().output_at(pos.x, pos.y) else { return };
        match p.mode {
            ShotMode::Screen => self.shot_pick(Take::Output(output)),
            ShotMode::Window => {
                if let Some(id) = self.shot_window_at(pos) {
                    self.shot_pick(self.shot_window_take(id));
                }
            }
            // A client that draws the overlay leads the selection under its
            // own pointer, and tells the area as it lets go ([`Self::shot_client_area`]).
            ShotMode::Area if client_leads_area(self.shot.drawn_there, self.shot.by_client) => {}
            ShotMode::Area => {
                let here = p.area.filter(|(o, _)| *o == output).map(|(_, r)| r);
                let (drag, kept) = Drag::press(p.kind, here, (pos.x, pos.y));
                if let Some(p) = &mut self.shot.picker {
                    p.drag = Some(drag);
                    // ⇧⊞4 lets its last selection go; the panel keeps its own.
                    if kept != here {
                        p.area = kept.map(|r| (output, r));
                    }
                }
            }
        }
    }

    /// The button went up: ⇧⊞4 takes what was dragged out; the panel keeps
    /// the selection for «Снять».
    pub(super) fn shot_release(&mut self) {
        let Some(p) = &self.shot.picker else { return };
        let Some(drag) = p.drag else { return };
        let (kind, area) = (p.kind, p.area);
        let o = area.map_or(p.output, |(o, _)| o);
        // A sliver dragged out is not a selection: the one before it stays.
        let fallback = self.shot.last_area.filter(|(lo, _)| *lo == o).map_or_else(|| default_area(self.wm.screen(o)), |(_, r)| r);
        let released = drag.release(kind, area.map(|(_, r)| r), fallback);
        let Some(p) = &mut self.shot.picker else { return };
        p.drag = None;
        match released {
            Released::Take(r) => return self.shot_pick(Take::Region(o, r)),
            Released::Area(a) => p.area = a.map(|r| (o, r)),
        }
        if kind != ShotKind::Quick {
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// A client that draws the overlay let go of `area` on `output` (in the
    /// shared logical space): ⇧⊞4 takes it, the panel keeps it for «Снять»,
    /// as when let go of here ([`Self::shot_release`]).
    pub(crate) fn shot_client_area(&mut self, output: OutputId, area: Rect) {
        let Some(p) = self.shot.picker.as_mut().filter(|p| p.mode == ShotMode::Area) else {
            tracing::debug!(?area, "screenshot: the client let go of an area with no area picker open");
            return;
        };
        if p.kind == ShotKind::Quick {
            return self.shot_pick(Take::Region(output, area));
        }
        p.area = Some((output, area));
        self.frame.redraw(Redraw::Shot);
    }

    /// The topmost window at `pos`, on any screen.
    pub(super) fn shot_window_at(&self, pos: Point<f64, Logical>) -> Option<WindowId> {
        let (x, y) = (pos.x as f32, pos.y as f32);
        self.wm.desktop().placements().into_iter().rev().find(|p| contains(p.frame, x, y)).map(|p| p.id)
    }

    /// Window `id` as a capture takes it: framed, with its shadow unless
    /// Alt is held (as ⌥ leaves it out on a Mac).
    pub(super) fn shot_window_take(&self, id: WindowId) -> Take {
        let alt = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().alt);
        Take::Window { id, shadow: !alt }
    }

    /// What a capture of a window shows of it, in the shared logical
    /// space: its frame (the shadow falls around it).
    pub(super) fn shot_window_rect(&self, id: WindowId) -> Option<Rect> {
        self.wm.desktop().placements().into_iter().find(|p| p.id == id).map(|p| p.frame)
    }
}
