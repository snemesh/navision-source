// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Other programs' panels, docks, launchers, notifications and wallpapers
//! (wlr-layer-shell): where they are drawn, what room they take, who gets
//! the keyboard and the pointer. The protocol side is `handlers::layer_shell`;
//! Smithay's `LayerMap` of each output places them: a surface lives on the
//! output its client asked for, or on the active one, and is closed when
//! that output goes away.
//!
//! Stack, bottom to top ([`LayerSlot`]): NovaOS's wallpaper; background and
//! bottom layers; windows; NovaOS's top bar and dock; the top layer;
//! NovaOS's panels and the Vox orb; the overlay layer; the cursor. A
//! focused fullscreen window covers the top layer as well. Popups of
//! background, bottom and top layer surfaces are drawn over the top layer,
//! so a menu of a desktop widget is not hidden by windows.
//!
//! Exclusive zones are taken from the edges of their output first; NovaOS's
//! bars go inside what is left ([`nova_shell_ui::ShellInput::zone`]), and the
//! windows' work area inside them, so maximized and tiled windows reflow.
//! A background surface covering the whole output replaces NovaOS's
//! wallpaper there, which is then neither drawn nor (on no output) animated.
//!
//! Keyboard ([`NovaState::keyboard_target`]): the topmost mapped top or
//! overlay surface that asks for exclusive interactivity takes the keyboard
//! while it is mapped. An on-demand surface (or an exclusive one on the
//! bottom and background layers) gets it when clicked and gives it back
//! when the user clicks anything else or focus moves to a window.

use crate::frame::clock::Redraw;
use crate::frame::layer_cover::hides_wallpaper;
use crate::state::NovaState;
use nova_core::{OutputId, Rect, WindowId};
use nova_shell_ui::{Action, Hit, LayerSlot};
use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{layer_map_for_output, LayerMap, LayerSurface, WindowSurfaceType},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::wlr_layer::{KeyboardInteractivity, Layer, LayerSurfaceData},
    },
};

/// NovaOS's own record of the layer surfaces; where they are is the
/// output's `LayerMap`.
#[derive(Default)]
pub struct Layers {
    /// The surface that got the keyboard on demand (a click).
    focus: Option<WlSurface>,
    /// Surfaces showing a buffer.
    shown: Vec<WlSurface>,
    /// Surfaces a null buffer unmapped, and their output: out of its map
    /// until they ask to be configured again with a commit without a buffer.
    unmapped: Vec<(LayerSurface, Output)>,
}

/// A layer surface (or one of its popups) under the pointer.
#[derive(Debug, Clone)]
pub struct LayerHit {
    /// The layer surface itself: it is what may get the keyboard.
    pub layer: WlSurface,
    /// The surface hit, and where its origin is in the shared logical space.
    pub surface: WlSurface,
    pub origin: Point<f64, Logical>,
}

/// What the pointer is over, from the top of the stack down.
#[derive(Debug, Clone)]
pub enum Under {
    Layer(LayerHit),
    /// NovaOS's chrome: a click is this shell action.
    Shell(Action),
    /// Nothing above the windows: a window, a built-in window, then the
    /// layers under the windows or the wallpaper.
    Windows,
}

/// [`Under`] as the hit test finds it: the shell's hit is borrowed from
/// the scene its output drew, with that output, so the pointer's motion
/// clones nothing ([`NovaState::under_ref`]).
#[derive(Debug)]
pub enum UnderRef<'a> {
    Layer(LayerHit),
    Shell(OutputId, &'a Hit),
    Windows,
}

/// The layers of a slot whose surfaces, and then whose popups, are drawn
/// there, each bottom to top.
pub fn slot_layers(slot: LayerSlot) -> (&'static [Layer], &'static [Layer]) {
    match slot {
        LayerSlot::Below => (&[Layer::Background, Layer::Bottom], &[]),
        LayerSlot::Top => (&[Layer::Top], &[Layer::Background, Layer::Bottom, Layer::Top]),
        LayerSlot::Overlay => (&[Layer::Overlay], &[Layer::Overlay]),
    }
}

/// Which surface takes the keyboard exclusively: the topmost mapped one on
/// the top or overlay layer that asks for it. `layers` are in map order.
pub fn exclusive_keyboard(layers: &[(Layer, KeyboardInteractivity, bool)]) -> Option<usize> {
    [Layer::Overlay, Layer::Top].into_iter().find_map(|wanted| {
        layers
            .iter()
            .rposition(|&(layer, keyboard, mapped)| layer == wanted && keyboard == KeyboardInteractivity::Exclusive && mapped)
    })
}

/// A layer surface may get the keyboard by a click: on demand, or
/// exclusive where exclusivity does not apply.
pub fn takes_keyboard_on_click(layer: Layer, keyboard: KeyboardInteractivity) -> bool {
    match keyboard {
        KeyboardInteractivity::OnDemand => true,
        KeyboardInteractivity::Exclusive => matches!(layer, Layer::Background | Layer::Bottom),
        KeyboardInteractivity::None => false,
    }
}

/// The surface has a buffer to show.
pub fn has_buffer(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false)
}

/// What the topmost window of `stack` (bottom to top) other than `opening`
/// shows, the first that shows anything: where the keys go while `opening`
/// has the focus and no buffer yet. A program that is slow to draw, or
/// never does, leaves the keyboard with the window the user still sees.
pub fn shown_behind<T>(stack: &[WindowId], opening: WindowId, shows: impl Fn(WindowId) -> Option<T>) -> Option<T> {
    stack.iter().rev().filter(|&&id| id != opening).find_map(|&id| shows(id))
}

fn initial_configure_sent(layer: &LayerSurface) -> bool {
    with_states(layer.wl_surface(), |states| {
        states.data_map.get::<LayerSurfaceData>().is_some_and(|d| d.lock().unwrap().initial_configure_sent)
    })
}

/// Where a mapped layer surface's origin is on its output.
pub fn layer_origin(map: &LayerMap, layer: &LayerSurface) -> Option<Point<i32, Logical>> {
    Some(map.layer_geometry(layer)?.loc - layer.bbox().loc)
}

impl Layers {
    /// Focus moved to a window: a layer surface that had the keyboard on
    /// demand gives it back (an exclusive one keeps it, see `layer_keyboard`).
    pub fn drop_focus(&mut self) {
        self.focus = None;
    }
}

impl NovaState {
    /// The outputs whose layer maps hold surfaces, in order.
    fn layer_outputs(&self) -> Vec<Output> {
        self.wm.heads().iter().map(|h| h.output.clone()).collect()
    }

    /// A commit of a surface that is no window: if it is a layer surface,
    /// configure, place, unmap or map it. Returns whether it was one.
    pub fn layer_commit(&mut self, surface: &WlSurface) -> bool {
        let buffer = has_buffer(surface);
        let mut found = false;
        for output in self.layer_outputs() {
            let mut map = layer_map_for_output(&output);
            let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).cloned() else { continue };
            found = true;
            let shown = self.layers.shown.contains(surface);
            if !initial_configure_sent(&layer) {
                // The first commit says where the client wants to be.
                map.arrange();
                layer.layer_surface().send_configure();
            } else if shown && !buffer {
                // A null buffer unmaps it: it takes no room until it
                // commits without a buffer again and is configured anew.
                map.unmap_layer(&layer);
                self.layers.shown.retain(|s| s != surface);
                self.layers.unmapped.push((layer, output.clone()));
            } else {
                if buffer && !shown {
                    self.layers.shown.push(surface.clone());
                }
                // Size, anchors, margins or the exclusive zone may have changed.
                map.arrange();
            }
            break;
        }
        if !found {
            let Some(i) = self.layers.unmapped.iter().position(|(l, _)| l.wl_surface() == surface) else { return false };
            let (layer, output) = self.layers.unmapped.remove(i);
            let mut map = layer_map_for_output(&output);
            if map.map_layer(&layer).is_ok() {
                if buffer {
                    self.layers.shown.push(surface.clone());
                } else {
                    layer.layer_surface().send_configure();
                }
            }
        }
        self.layers_changed();
        true
    }

    /// A new layer surface goes into the map of its output (the active one
    /// when the client leaves the choice to the compositor); it is
    /// configured at its first commit.
    pub fn add_layer(&mut self, layer: LayerSurface, output: Option<Output>) {
        let ours = output.filter(|o| self.wm.head_of(o).is_some());
        let Some(output) = ours.or_else(|| self.wm.active().map(|h| h.output.clone())) else {
            layer.layer_surface().send_close();
            return;
        };
        if let Err(err) = layer_map_for_output(&output).map_layer(&layer) {
            tracing::warn!(%err, "cannot map a layer surface");
        }
        tracing::debug!(namespace = layer.namespace(), output = %output.name(), "layer surface");
    }

    /// A layer surface was destroyed.
    pub fn remove_layer(&mut self, surface: &WlSurface) {
        self.layers.shown.retain(|s| s != surface);
        self.layers.unmapped.retain(|(l, _)| l.wl_surface() != surface);
        if self.layers.focus.as_ref() == Some(surface) {
            self.layers.focus = None;
        }
        for output in self.layer_outputs() {
            let mut map = layer_map_for_output(&output);
            if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).cloned() {
                map.unmap_layer(&layer);
            }
            map.cleanup();
        }
        self.layers_changed();
    }

    /// An output is going away: its layer surfaces hear `closed`, as the
    /// protocol says, and leave its map.
    pub fn close_layers_on(&mut self, output: &Output) {
        let mut map = layer_map_for_output(output);
        let layers: Vec<LayerSurface> = map.layers().cloned().collect();
        for layer in layers {
            layer.layer_surface().send_close();
            map.unmap_layer(&layer);
            self.layers.shown.retain(|s| s != layer.wl_surface());
        }
        drop(map);
        self.layers.unmapped.retain(|(l, o)| {
            if o == output {
                l.layer_surface().send_close();
            }
            o != output
        });
    }

    /// Place the layer surfaces again (an output changed size).
    pub fn arrange_layers(&mut self) {
        for output in self.layer_outputs() {
            layer_map_for_output(&output).arrange();
        }
        self.layers_changed();
    }

    /// Layer surfaces appeared, moved, changed or went away: the work
    /// areas, the keyboard and the next frame follow.
    fn layers_changed(&mut self) {
        let zones: Vec<_> = self
            .wm
            .heads()
            .iter()
            .map(|h| {
                let zone = layer_map_for_output(&h.output).non_exclusive_zone();
                let s = self.wm.screen(h.id);
                (h.id, Rect::new(s.x + zone.loc.x as f32, s.y + zone.loc.y as f32, zone.size.w as f32, zone.size.h as f32))
            })
            .collect();
        for (id, zone) in zones {
            let fx = self.wm.set_zone(id, zone, &self.shell.theme().shell);
            self.run_effects(fx);
        }
        self.refresh_keyboard_focus();
        self.frame.redraw(Redraw::Windows);
    }

    /// The layer surface holding the keyboard: exclusive (on the active
    /// output first), else on demand.
    pub fn layer_keyboard(&self) -> Option<WlSurface> {
        let active = self.wm.desktop().active_output();
        let mut heads: Vec<&crate::windows::wm::Head> = self.wm.heads().iter().collect();
        heads.sort_by_key(|h| h.id != active);
        let mut demand = None;
        for head in heads {
            let map = layer_map_for_output(&head.output);
            let layers: Vec<&LayerSurface> = map.layers().collect();
            let states: Vec<_> = layers
                .iter()
                .map(|l| {
                    let s = l.cached_state();
                    (s.layer, s.keyboard_interactivity, self.layers.shown.contains(l.wl_surface()))
                })
                .collect();
            if let Some(i) = exclusive_keyboard(&states) {
                return Some(layers[i].wl_surface().clone());
            }
            let Some(focus) = self.layers.focus.as_ref() else { continue };
            if let Some(i) = layers.iter().position(|l| l.wl_surface() == focus) {
                let (layer, keyboard, mapped) = states[i];
                demand = (mapped && takes_keyboard_on_click(layer, keyboard)).then(|| focus.clone());
            }
        }
        demand
    }

    /// A click on a layer surface (`Some`) or anywhere else (`None`): an
    /// on-demand surface gets the keyboard, and gives it back.
    pub fn click_layer(&mut self, layer: Option<&WlSurface>) {
        let takes = layer.filter(|surface| {
            self.wm.heads().iter().any(|h| {
                let map = layer_map_for_output(&h.output);
                map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some_and(|l| {
                    let s = l.cached_state();
                    takes_keyboard_on_click(s.layer, s.keyboard_interactivity)
                })
            })
        });
        if self.layers.focus.as_ref() != takes {
            self.layers.focus = takes.cloned();
            self.refresh_keyboard_focus();
        }
    }

    /// What the pointer is over: other programs' layers and NovaOS's chrome
    /// in the order the last frame of its output drew them, down to the windows.
    /// A click acts on it, so the shell's action is its own copy.
    pub fn under(&self, pos: Point<f64, Logical>) -> Under {
        match self.under_ref(pos) {
            UnderRef::Layer(hit) => Under::Layer(hit),
            UnderRef::Shell(_, hit) => Under::Shell(hit.action.clone()),
            UnderRef::Windows => Under::Windows,
        }
    }

    /// The same hit test, borrowing the shell's hit.
    pub fn under_ref(&self, pos: Point<f64, Logical>) -> UnderRef<'_> {
        let Some(head) = self.wm.head_at(pos) else { return UnderRef::Windows };
        let Some(scene) = self.shell.scene(head.id) else { return UnderRef::Windows };
        let s = self.wm.screen(head.id);
        for hit in scene.hits_under(pos.x as f32 - s.x, pos.y as f32 - s.y) {
            match &hit.action {
                Action::Layers(slot) => {
                    if let Some(layer) = self.layer_under(*slot, pos) {
                        return UnderRef::Layer(layer);
                    }
                }
                Action::Client(_) => return UnderRef::Windows,
                _ => return UnderRef::Shell(head.id, hit),
            }
        }
        UnderRef::Windows
    }

    /// The layer surface of a slot under a point, topmost first: popups
    /// over surfaces, as they are drawn.
    pub fn layer_under(&self, slot: LayerSlot, pos: Point<f64, Logical>) -> Option<LayerHit> {
        let head = self.wm.head_at(pos)?;
        let s = self.wm.screen(head.id);
        let offset = Point::<f64, Logical>::from((s.x as f64, s.y as f64));
        let local = pos - offset;
        let map = layer_map_for_output(&head.output);
        let (surfaces, popups) = slot_layers(slot);
        let hit = |kinds: &[Layer], ty: WindowSurfaceType| {
            kinds.iter().rev().find_map(|kind| {
                map.layers_on(*kind).rev().find_map(|layer| {
                    let origin = layer_origin(&map, layer)?;
                    let (surface, at) = layer.surface_under(local - origin.to_f64(), ty)?;
                    Some(LayerHit { layer: layer.wl_surface().clone(), surface, origin: (at + origin).to_f64() + offset })
                })
            })
        };
        hit(popups, WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE)
            .or_else(|| hit(surfaces, WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE))
    }

    /// A background or bottom surface covers the whole of an output and
    /// hides the wallpaper (a foreign wallpaper, not desktop widgets:
    /// [`hides_wallpaper`]): NovaOS's wallpaper is neither drawn nor
    /// animated there.
    pub fn wallpaper_covered_on(&self, id: OutputId) -> bool {
        let Some(head) = self.wm.head(id) else { return false };
        let map = layer_map_for_output(&head.output);
        let s = self.wm.screen(id);
        let screen = smithay::utils::Rectangle::<i32, Logical>::from_size((s.w.round() as i32, s.h.round() as i32).into());
        [Layer::Background, Layer::Bottom].into_iter().any(|kind| {
            map.layers_on(kind).any(|l| {
                let over = map.layer_geometry(l).filter(|g| g.contains_rect(screen));
                self.layers.shown.contains(l.wl_surface()) && over.is_some_and(|g| hides_wallpaper(l.wl_surface(), g.loc.into(), screen))
            })
        })
    }

    /// The surface the keyboard belongs to now: a lock surface while
    /// locked (the active output's first); else a layer surface holding
    /// it; else the focused window.
    pub fn keyboard_target(&self) -> Option<WlSurface> {
        if self.lock.hides_desktop() {
            let active = self.wm.active().map(|h| &h.output);
            return self.lock.keyboard_surface(active).cloned();
        }
        // The password dialog owns the keyboard (`crate::chrome::password`).
        if self.password_shown() {
            return None;
        }
        // So does the command bar (`crate::chrome::command_bar`).
        if self.command_bar_open() {
            return None;
        }
        if let Some(layer) = self.layer_keyboard() {
            return Some(layer);
        }
        let focus = self.wm.desktop().focused()?;
        let window = self.wm.window(focus)?;
        // An X11 window has a surface once Xwayland paired it with one; it
        // is given the keyboard then (`surface_associated`).
        let surface = window.wl_surface()?.into_owned();
        // A Wayland window is given it once it shows, with its first buffer
        // (`handlers::compositor`): an older client (foot 1.16) crashes on a
        // keyboard enter before its first configure (#515). Until then the
        // keyboard stays with the window that is seen in front (#953).
        if window.toplevel().is_some() && !has_buffer(&surface) {
            let desktop = self.wm.desktop();
            return shown_behind(desktop.stack(desktop.active_workspace()), focus, |id| {
                let window = self.wm.window(id)?;
                let surface = window.wl_surface()?.into_owned();
                (window.toplevel().is_none() || has_buffer(&surface)).then_some(surface)
            });
        }
        Some(surface)
    }

    /// `surface` should have the keyboard and has not got it yet: the
    /// focused window showed its first buffer. Cheap for the steady state,
    /// a window drawing with the keyboard already.
    pub fn shows_unfocused(&self, surface: &WlSurface) -> bool {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus());
        focused.as_ref() != Some(surface) && self.keyboard_target().as_ref() == Some(surface)
    }

    /// Give the keyboard (and text input) to [`Self::keyboard_target`].
    pub fn refresh_keyboard_focus(&mut self) {
        let target = self.keyboard_target();
        if let Some(keyboard) = self.seat.get_keyboard() {
            // The same focus again is nothing new to Smithay.
            keyboard.set_focus(self, target.clone(), smithay::utils::SERIAL_COUNTER.next_serial());
        }
        // Smithay reports focus moves only to a surface; focus going to None
        // (the last window closed) must reach text-input too.
        self.protocols.text_input_mut().focus_changed(target.as_ref());
        // An X11 window hears of it from the X server too; one that lost
        // the keyboard to the lock or a layer surface hears it is gone.
        let x11 = target.as_ref().and_then(|t| self.wm.window_id(t)).and_then(|id| self.wm.window(id)?.x11_surface().cloned());
        self.focus_x11(x11);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyboardInteractivity::{Exclusive, None as NoKeys, OnDemand};

    /// #953: keys typed while a program opens went nowhere.
    #[test]
    fn a_window_yet_to_draw_leaves_the_keys_with_the_one_in_front() {
        let id = WindowId;
        let drawn = |shown: &'static [u64]| move |w: WindowId| shown.contains(&w.0).then_some(w);
        let stack = [id(1), id(2), id(3), id(4)];
        assert_eq!(shown_behind(&stack, id(4), drawn(&[1, 2, 3])), Some(id(3)), "the topmost of the rest");
        assert_eq!(shown_behind(&stack, id(4), drawn(&[1, 4])), Some(id(1)), "past the ones that show nothing, never itself");
        assert_eq!(shown_behind(&stack, id(2), drawn(&[1, 3, 4])), Some(id(4)), "wherever it is in the stack");
        assert_eq!(shown_behind(&[id(4)], id(4), drawn(&[4])), None, "alone: nobody to type to");
        assert_eq!(shown_behind(&stack, id(4), drawn(&[])), None);
    }

    #[test]
    fn the_topmost_mapped_exclusive_surface_takes_the_keyboard() {
        assert_eq!(exclusive_keyboard(&[]), None);
        let layers = [
            (Layer::Top, Exclusive, true),
            (Layer::Overlay, OnDemand, true),
            (Layer::Top, Exclusive, true),
            (Layer::Bottom, Exclusive, true),
        ];
        assert_eq!(exclusive_keyboard(&layers), Some(2), "the later of two on one layer");
        let with_overlay = [(Layer::Overlay, Exclusive, true), (Layer::Top, Exclusive, true)];
        assert_eq!(exclusive_keyboard(&with_overlay), Some(0), "overlay is above top");
        let unmapped = [(Layer::Overlay, Exclusive, false), (Layer::Top, NoKeys, true)];
        assert_eq!(exclusive_keyboard(&unmapped), None, "only while mapped");
        assert_eq!(exclusive_keyboard(&[(Layer::Background, Exclusive, true)]), None, "not below the windows");
    }

    #[test]
    fn clicks_give_the_keyboard_on_demand() {
        assert!(takes_keyboard_on_click(Layer::Top, OnDemand));
        assert!(takes_keyboard_on_click(Layer::Bottom, Exclusive), "exclusivity means nothing under the windows");
        assert!(!takes_keyboard_on_click(Layer::Overlay, Exclusive), "it has the keyboard already");
        assert!(!takes_keyboard_on_click(Layer::Top, NoKeys));
    }

    #[test]
    fn popups_of_lower_layers_are_drawn_over_the_windows() {
        let (surfaces, popups) = slot_layers(LayerSlot::Below);
        assert_eq!(surfaces, [Layer::Background, Layer::Bottom]);
        assert!(popups.is_empty());
        let (surfaces, popups) = slot_layers(LayerSlot::Top);
        assert_eq!(surfaces, [Layer::Top]);
        assert_eq!(popups, [Layer::Background, Layer::Bottom, Layer::Top]);
        assert_eq!(slot_layers(LayerSlot::Overlay), (&[Layer::Overlay][..], &[Layer::Overlay][..]));
    }
}
