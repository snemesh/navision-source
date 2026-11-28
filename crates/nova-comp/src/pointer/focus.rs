// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who has the pointer: the client surface under it, or NovaOS's chrome
//! with the button it lights up ([`nova_shell_ui::highlights`]) and its
//! cursor: a resize arrow over a window's resize band, else the arrow.
//!
//! The pointer is given out as it moves, and again after a frame whose
//! scene changed: a window that closed, opened, moved or came forward
//! under a pointer at rest hands it to what is there now, and a shell
//! button that appeared under it lights up, without waiting for the mouse
//! to move. On a glass button ([`pressable`]) the light follows the pointer.
//! Each time, one hit test ([`NovaState::pick`]) finds all of it.

use crate::frame::clock::Redraw;
use crate::{windows::layers::UnderRef, state::NovaState};
use crate::windows::motion::Pose;
use nova_core::{OutputId, Rect, WindowId};
use nova_ipc::Frame;
use nova_shell_ui::{highlights, lit_by_action, pressable, Action, Edge, Hit, LayerSlot, Scene};
use smithay::{
    input::pointer::{CursorIcon, CursorImageStatus, MotionEvent, PointerHandle},
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Point, SERIAL_COUNTER},
};

/// What the pointer was last given.
#[derive(Debug, Default)]
pub struct Pointed {
    /// The client surface it went to, and where that surface's origin was.
    client: Option<(WlSurface, Point<f64, Logical>)>,
    /// The shell button it lights up, on the output that draws it.
    shell: Option<(OutputId, Hit)>,
    /// Where it was then.
    at: Point<f64, Logical>,
    /// A scene was drawn since: what lies under a pointer at rest may differ.
    stale: bool,
}

impl Pointed {
    /// Whether the pointer was last given out at `pos`.
    pub(crate) fn is_at(&self, pos: Point<f64, Logical>) -> bool {
        self.at == pos
    }

    /// The button the pointer lights up on `output`.
    pub fn hover_on(&self, output: OutputId) -> Option<&Hit> {
        self.shell.as_ref().filter(|(o, _)| *o == output).map(|(_, hit)| hit)
    }

    /// The button it lights up, and the output that draws it.
    pub fn lit(&self) -> Option<(OutputId, &Hit)> {
        self.shell.as_ref().map(|(o, hit)| (*o, hit))
    }
}

/// What lies under the pointer at a point, found with one hit test
/// ([`NovaState::pick`]) and carried out by the rest.
struct Pick {
    /// The client surface that gets the pointer, and where its origin is.
    client: Option<(WlSurface, Point<f64, Logical>)>,
    /// NovaOS's cursor there, when no client surface has the pointer.
    cursor: CursorIcon,
    /// The shell button it lights up now.
    hover: Hover,
}

/// The shell button lit now against the one lit before.
#[derive(Debug, PartialEq)]
enum Hover {
    /// The same as before: nothing was cloned.
    Same,
    /// Another one, or none.
    Changed(Option<(OutputId, Hit)>),
}

impl Hover {
    /// `lit` against `before`; the hit is cloned only when it changed.
    fn of(lit: Option<(OutputId, &Hit)>, before: Option<(OutputId, &Hit)>) -> Self {
        if lit == before {
            Self::Same
        } else {
            Self::Changed(lit.map(|(o, hit)| (o, hit.clone())))
        }
    }
}

impl NovaState {
    /// What is under the pointer at `pos`, in one hit test: the lock
    /// surface while locked; else what is drawn there, top down. A
    /// `grabbed` pointer lights no button.
    fn pick(&self, pos: Point<f64, Logical>, grabbed: bool) -> Pick {
        let before = self.input.pointed().lit();
        let plain = |client| Pick { client, cursor: CursorIcon::Default, hover: Hover::of(None, before) };
        if self.lock.hides_desktop() {
            return plain(self.lock_surface_under(pos));
        }
        // The screenshot picker, or its thumbnail under the pointer.
        if self.shot_has_pointer(pos) {
            return plain(None);
        }
        match self.under_ref(pos) {
            UnderRef::Layer(hit) => plain(Some((hit.surface, hit.origin))),
            // Over NovaOS's chrome: our own cursor.
            UnderRef::Shell(output, hit) => Pick {
                client: None,
                cursor: match hit.action {
                    Action::Resize(_, edge) => resize_cursor(edge),
                    _ => CursorIcon::Default,
                },
                hover: Hover::of((!grabbed && highlights(&hit.action)).then_some((output, hit)), before),
            },
            UnderRef::Windows => plain(
                self.wm
                    .surface_under(pos)
                    .or_else(|| self.layer_under(LayerSlot::Below, pos).map(|hit| (hit.surface, hit.origin))),
            ),
        }
    }

    /// The stack changed under a pointer that did not move (a lock, an
    /// unlock): the pointer goes to what is there now.
    pub fn repick_pointer(&mut self) {
        let time = self.start.elapsed().as_millis() as u32;
        self.pointer_moved(self.input.pointer_pos(), time);
    }

    /// Give the pointer at `pos` to what is under it: a client surface, or
    /// NovaOS's chrome, which shows our own cursor and lights its button.
    pub(crate) fn point_at(&mut self, pointer: &PointerHandle<Self>, pos: Point<f64, Logical>, time: u32) {
        if self.shot_holds_hover(pos) {
            self.input.set_cursor_status(CursorImageStatus::default_named());
            return self.update_hover(pos, Hover::Same);
        }
        let pick = self.pick(pos, pointer.is_grabbed());
        self.give(pointer, pos, time, pick);
    }

    /// Carry out what [`Self::pick`] found at `pos`.
    fn give(&mut self, pointer: &PointerHandle<Self>, pos: Point<f64, Logical>, time: u32, pick: Pick) {
        if pick.client.is_none() && !pointer.is_grabbed() {
            self.input.set_cursor_status(CursorImageStatus::Named(pick.cursor));
        }
        if pick.client.as_ref().map(|c| &c.0) != self.input.pointed().client.as_ref().map(|c| &c.0) {
            tracing::debug!(target: "nova::cursor", to = ?pick.client.as_ref().map(|c| c.0.id()), image = ?self.input.cursor_status(), "the pointer goes to another surface");
        }
        self.input.pointed_mut().client = pick.client.clone();
        pointer.motion(self, pick.client, &MotionEvent { location: pos, serial: SERIAL_COUNTER.next_serial(), time });
        pointer.frame(self);
        // A grab the motion started lights nothing.
        let hover = if pointer.is_grabbed() { Hover::of(None, self.input.pointed().lit()) } else { pick.hover };
        self.update_hover(pos, hover);
    }

    /// Observe the layout already used for pointer hits on this output.
    /// Returning its desktop frame here also keeps the focus check and the
    /// coordinates used to translate the screenshot in the same dispatch.
    pub(crate) fn focused_input_frame(&self, id: WindowId) -> Result<Option<Frame>, String> {
        let d = self.wm.desktop();
        let w = d.window(id).ok_or_else(|| format!("window {} is gone", id.0))?;
        if self.lock.hides_desktop() || d.focused() != Some(id) {
            return Err(format!("window {} no longer has focus", id.0));
        }
        // While the window has no buffer yet the seat can still belong to
        // the window behind it. A shell panel or layer can also have the keys.
        let seat_focus = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        let seat_window = seat_focus.and_then(|s| self.wm.window_id(&s).or_else(|| self.wm.window_id(&self.protocols.surface_root(&s))));
        if seat_window != Some(id) {
            return Ok(None);
        }
        let Some(frame) = d.frame(id) else { return Ok(None) };
        let output = self.wm.screen(w.output);
        let local = Rect { x: frame.x - output.x, y: frame.y - output.y, ..frame };
        let drawn = self.shell.scene(w.output).and_then(|s| s.parts.focused_frame);
        if drawn != Some((id, local)) || !self.wm.committed_for_input(id) {
            return Ok(None);
        }
        // The previous drawn frame can still match just as a motion starts.
        // Include a workspace slide or a flight out of the dock on this output.
        let moving = if w.parent.is_some() {
            self.dialogs.pose(id) != (1.0, 1.0)
        } else {
            self.window_motion.pose(id) != Pose::REST || self.window_motion.morphing(id).is_some()
        };
        if moving || self.desk_slide.outputs().any(|out| out == w.output) || self.shell.flights().hides(d.root(id)) {
            return Ok(None);
        }
        Ok(Some(Frame { x: frame.x, y: frame.y, w: frame.w, h: frame.h }))
    }

    /// An output drew `scene`: clicks there are tested against it from now
    /// on, and the pointer is given out anew after the frame.
    pub fn scene_drawn(&mut self, output: OutputId, scene: Scene) {
        self.segments_drawn(output, &scene);
        self.shell.set_scene(output, scene);
        self.input.pointed_mut().stale = true;
        self.agent_fronts();
    }

    /// After a frame with a new scene: a pointer at rest goes to what is
    /// under it now, and only if that changed, so a client hears nothing
    /// while its window stays put under the pointer.
    pub fn refresh_pointer(&mut self) {
        if !std::mem::take(&mut self.input.pointed_mut().stale) {
            return;
        }
        // A drag or a click held on a window keeps the pointer where it is.
        let Some(pointer) = self.seat.get_pointer().filter(|p| !p.is_grabbed()) else { return };
        let pos = self.input.pointer_pos();
        if self.shot_holds_hover(pos) {
            return;
        }
        let pick = self.pick(pos, false);
        if pick.client != self.input.pointed().client {
            let time = self.start.elapsed().as_millis() as u32;
            self.give(&pointer, pos, time, pick);
            if self.input.show_cursor() {
                self.frame.move_cursor();
            }
            return;
        }
        let shell = CursorImageStatus::Named(pick.cursor);
        self.update_hover(pos, pick.hover);
        // Still over our chrome: a resize band may have come under it.
        if self.input.pointed().client.is_none() && *self.input.cursor_status() != shell {
            self.input.set_cursor_status(shell);
            if self.input.show_cursor() { self.frame.move_cursor(); }
        }
    }

    /// Light the shell button under the pointer; a change is redrawn, and
    /// so is the pointer moving on a glass button, whose light follows it.
    /// A glass button held down hears where the pointer is.
    fn update_hover(&mut self, pos: Point<f64, Logical>, hover: Hover) {
        let moved = pos != self.input.pointed().at;
        match hover {
            Hover::Changed(hover) => {
                // Only a pointer that moves takes the command bar's selection: a bar
                // opening under one at rest keeps its first row (the kit's `pointerenter`).
                if moved {
                    self.command_hover(hover.as_ref().map(|(_, hit)| &hit.action));
                }
                self.tray_hover(hover.as_ref().map(|(_, hit)| &hit.action));
                // The same dock icon laid at another place (a magnified dock
                // lays it out anew under the pointer each frame) looks the
                // same: the frame that moved it already shows it lit.
                let moved_only = match (&hover, self.input.pointed().lit()) {
                    (Some((o, hit)), Some((was, before))) => *o == was && hit.action == before.action && lit_by_action(&hit.action),
                    _ => false,
                };
                // A hand onto another button ticks; a scene changing under a
                // pointer at rest does not.
                if moved && !moved_only {
                    let before = self.input.pointed().lit().map(|(_, hit)| hit.action.clone());
                    self.hover_sound(hover.as_ref().map(|(_, hit)| hit), before.as_ref());
                }
                self.input.pointed_mut().shell = hover;
                if !moved_only { self.frame.redraw(Redraw::Pointer); }
            }
            Hover::Same if moved => {
                // Taken out for the call and put back, not cloned.
                let lit = self.input.pointed_mut().shell.take();
                self.command_hover(lit.as_ref().map(|(_, hit)| &hit.action));
                if lit.as_ref().is_some_and(|(_, hit)| pressable(&hit.action)) {
                    self.frame.redraw(Redraw::Pointer);
                }
                self.input.pointed_mut().shell = lit;
            }
            Hover::Same => {}
        }
        self.input.pointed_mut().at = pos;
        self.press_follow();
    }
}

/// The cursor over the edge of NovaOS's frame a window is resized from, as
/// clients that draw their own frame name it.
fn resize_cursor(edge: Edge) -> CursorIcon {
    match edge {
        Edge::Top => CursorIcon::NResize,
        Edge::Bottom => CursorIcon::SResize,
        Edge::Left => CursorIcon::WResize,
        Edge::Right => CursorIcon::EResize,
        Edge::TopLeft => CursorIcon::NwResize,
        Edge::TopRight => CursorIcon::NeResize,
        Edge::BottomLeft => CursorIcon::SwResize,
        Edge::BottomRight => CursorIcon::SeResize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    #[test]
    fn every_edge_of_our_frame_shows_its_resize_cursor() {
        assert_eq!(resize_cursor(Edge::BottomRight), CursorIcon::SeResize);
        assert_eq!(resize_cursor(Edge::TopLeft), CursorIcon::NwResize);
        assert_eq!(resize_cursor(Edge::Left), CursorIcon::WResize);
        assert_eq!(resize_cursor(Edge::Bottom), CursorIcon::SResize);
    }

    #[test]
    fn the_lit_button_is_cloned_only_when_it_changes() {
        let (out, other) = (OutputId(0), OutputId(1));
        let hit = Hit { rect: RectF::new(0.0, 0.0, 10.0, 10.0), action: Action::OpenFiles };
        let next = Hit { rect: RectF::new(10.0, 0.0, 10.0, 10.0), action: Action::OpenEditor };
        assert_eq!(Hover::of(Some((out, &hit)), Some((out, &hit))), Hover::Same);
        assert_eq!(Hover::of(None, None), Hover::Same);
        assert_eq!(Hover::of(Some((out, &next)), Some((out, &hit))), Hover::Changed(Some((out, next.clone()))));
        assert_eq!(Hover::of(Some((other, &hit)), Some((out, &hit))), Hover::Changed(Some((other, hit.clone()))), "the same button on another output");
        assert_eq!(Hover::of(None, Some((out, &hit))), Hover::Changed(None));
    }
}
