// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows shown straight from their buffers on a monitor's own planes
//! (direct scan-out): a window whose only change is a new buffer then costs
//! the compositor no drawing at all, only a plane update in the atomic
//! commit. Smithay's `DrmCompositor` puts a surface on a free overlay plane
//! by itself when nothing drawn on the primary plane lies over it and the
//! plane takes the buffer's format and modifier; this module tells clients
//! which modifiers those are and says in the log how each window fares.
//!
//! The format: every client first gets the default dmabuf feedback (the
//! render node's formats; `crate::handlers::dmabuf`). A window that could
//! have gone on a plane but for its buffer's format (`FormatUnsupported`),
//! or that is on one, gets a feedback with a scan-out tranche first: the
//! formats the CRTC's planes take, so that it allocates its next buffers
//! displayable. One whose buffer the kernel refused (`ScanoutFailed`) goes
//! back to the default. The choice holds otherwise: a menu over a window
//! for a moment does not make it reallocate (as anvil's
//! `select_dmabuf_feedback` would).
//!
//! The log: one line each time a window's main surface comes onto a plane,
//! is kept off one for its format or by the kernel, or is drawn for
//! another reason than before (it lies still in the flat layer, its buffer
//! is shm, or what kind of element lies over it on the primary plane),
//! with the buffer's format, modifier and size.

mod lift;
mod pointer;

pub(super) use lift::lift;
pub(super) use pointer::{window_rects, PointerOverPlanes};

use crate::{render::compose::Composed, windows::wm::WindowManager};
use smithay::{
    backend::{
        allocator::{
            dmabuf::Dmabuf,
            format::FormatSet,
            Buffer,
        },
        drm::DrmNode,
        renderer::{
            element::{Element, Id, RenderElementPresentationState as Shown, RenderElementStates, RenderingReason},
            utils::RendererSurfaceStateUserData,
        },
    },
    output::Output,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource, Weak},
    utils::{Physical, Rectangle, Scale},
    reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags,
    wayland::{
        compositor::{with_states, with_surface_tree_downward, SurfaceData, TraversalAction},
        dmabuf::{get_dmabuf, DmabufFeedback, DmabufFeedbackBuilder, SurfaceDmabufFeedbackState},
        seat::WaylandFocus,
    },
};
use std::collections::HashMap;

/// Which feedback a surface was last sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    Render,
    Scanout,
}

/// How a window's main surface reached the screen in a frame, as far as
/// the log tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// On a plane of its own.
    Plane,
    /// Drawn: something lies over it, no plane was free, or it was not
    /// tried.
    Drawn,
    /// Drawn: no plane takes its buffer's format and modifier.
    Format,
    /// Drawn: the kernel refused it on every plane tried.
    Refused,
}

impl Fate {
    fn of(shown: Shown) -> Option<Self> {
        match shown {
            Shown::ZeroCopy => Some(Fate::Plane),
            Shown::Rendering { reason: None } => Some(Fate::Drawn),
            Shown::Rendering { reason: Some(RenderingReason::FormatUnsupported) } => Some(Fate::Format),
            Shown::Rendering { reason: Some(RenderingReason::ScanoutFailed) } => Some(Fate::Refused),
            Shown::Skipped => None,
        }
    }

    /// The feedback a surface of this fate should have; `None`: as it was.
    fn wants(self) -> Option<Sent> {
        match self {
            Fate::Plane | Fate::Format => Some(Sent::Scanout),
            Fate::Refused => Some(Sent::Render),
            Fate::Drawn => None,
        }
    }

}

/// The feedbacks of one monitor, and what each surface on it got.
pub(super) struct Scanout {
    render: DmabufFeedback,
    scanout: DmabufFeedback,
    /// With the surface itself, to forget it once it is gone.
    sent: HashMap<Id, (Sent, Weak<WlSurface>)>,
    told: HashMap<Id, Told>,
}

impl Scanout {
    /// The feedbacks for a monitor whose planes take `planes`: clients
    /// render on `render_node`, which imports `client_formats` (the
    /// default feedback's), and the display is `card`. `None` when the
    /// format table cannot be made (the default feedback stays).
    pub(super) fn new(render_node: DrmNode, card: DrmNode, client_formats: &FormatSet, planes: &FormatSet) -> Option<Self> {
        let displayable: Vec<_> = planes.iter().filter(|f| client_formats.contains(f)).copied().collect();
        let base = || DmabufFeedbackBuilder::new(render_node.dev_id(), client_formats.iter().copied());
        let built = base().build().and_then(|render| Ok((render, base().add_preference_tranche(card.dev_id(), Some(TrancheFlags::Scanout), displayable.iter().copied()).build()?)));
        match built {
            Ok((render, scanout)) => {
                tracing::info!(displayable = displayable.len(), "direct scan-out: windows learn the formats the planes take");
                Some(Self { render, scanout, sent: HashMap::new(), told: HashMap::new() })
            }
            Err(err) => {
                tracing::warn!(%err, "no scan-out feedback: windows keep the default formats");
                None
            }
        }
    }

    /// After a frame on `output` rendered from `composed` (first =
    /// topmost) at `scale` with `states`: each window's surfaces get the
    /// feedback their fate asks for, and the log hears of a main surface
    /// that came onto a plane, was kept off one, or is drawn for another
    /// reason than before ([`why_drawn`]). `no_overlay`: the frame put
    /// nothing on overlay planes, the pointer being over a window
    /// ([`PointerOverPlanes`]).
    pub(super) fn frame(&mut self, wm: &WindowManager, output: &Output, composed: &[Composed<'_>], scale: Scale<f64>, states: &RenderElementStates, no_overlay: bool) {
        for window in wm.windows_on(output) {
            let Some(root) = window.wl_surface() else { continue };
            // The surface that shows most of the window is what the log
            // follows: Chromium draws into a subsurface over a root that
            // only holds a background.
            let mut main: Option<(usize, WlSurface)> = None;
            with_surface_tree_downward(
                &root,
                (),
                |_, _, _| TraversalAction::DoChildren(()),
                |surface, data, _| {
                    let id = Id::from_wayland_resource(surface);
                    let shown = states.element_render_state(id.clone());
                    if let Some(area) = shown.map(|s| s.visible_area).filter(|a| main.as_ref().is_none_or(|(m, _)| a > m)) {
                        main = Some((area, surface.clone()));
                    }
                    let Some(fate) = shown.and_then(|s| Fate::of(s.presentation_state)) else { return };
                    let Some(want) = fate.wants() else { return };
                    // A surface that asked no feedback gets the default
                    // when it asks: nothing is sent, nothing recorded.
                    let Some(feedback) = SurfaceDmabufFeedbackState::from_states(data) else { return };
                    if self.sent.get(&id).map_or(Sent::Render, |(sent, _)| *sent) != want {
                        feedback.set_feedback(match want {
                            Sent::Render => &self.render,
                            Sent::Scanout => &self.scanout,
                        });
                        self.sent.insert(id, (want, surface.downgrade()));
                    }
                },
                |_, _, _| true,
            );
            let Some((_, surface)) = main else { continue };
            let id = Id::from_wayland_resource(&surface);
            let Some(fate) = states.element_render_state(id.clone()).and_then(|s| Fate::of(s.presentation_state)) else { continue };
            let buffer = dmabuf_of(&surface);
            let why = (fate == Fate::Drawn).then(|| why_drawn(&id, buffer.is_some(), composed, scale, states, no_overlay));
            let now = Told { fate, why: why.as_ref().map(|w| w.kind) };
            let was = self.told.insert(id, now);
            if now.worth_telling(was) {
                let app = wm.window_id(&root).map(|w| wm.app_id(w).to_owned()).unwrap_or_default();
                let buffer = buffer.map(|d| format!("{:?} {:?} {}×{}", d.format().code, d.format().modifier, d.width(), d.height())).unwrap_or_else(|| "shm".into());
                let why = why.map(|w| w.to_string()).unwrap_or_default();
                let subsurface = surface != *root;
                tracing::info!(app, subsurface, ?fate, was = ?was.map(|w| w.fate), why, buffer, "direct scan-out of a window");
            }
        }
        // Surfaces gone from the monitor are forgotten: back on it, they are
        // told of afresh; their feedback stays what was last sent, and is
        // remembered for as long as the surface lives — not longer, or every
        // surface there ever was would stay here for the whole session.
        self.told.retain(|id, _| states.element_render_state(id.clone()).is_some());
        self.sent.retain(|_, (_, surface)| surface.upgrade().is_ok());
    }
}

/// What the log last said of a window: its fate and, drawn, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Told {
    fate: Fate,
    why: Option<&'static str>,
}

impl Told {
    /// Worth a line when the window comes to it from `was`: onto a plane,
    /// off one for its format or by the kernel, or drawn for a new reason.
    /// A window drawn from its first frame for a reason is told once.
    fn worth_telling(self, was: Option<Told>) -> bool {
        was != Some(self)
    }
}

/// Why a window's main surface (`id`) was drawn and not put on a plane.
#[derive(Debug, Clone, PartialEq)]
struct Why {
    kind: &'static str,
    over: Option<Rectangle<i32, Physical>>,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.over {
            Some(r) => write!(f, "{} over it at {}x{}+{}+{}", self.kind, r.size.w, r.size.h, r.loc.x, r.loc.y),
            None => f.write_str(self.kind),
        }
    }
}

/// Why the window whose main surface (the one showing most of it) is `id` (`dmabuf`: its buffer is
/// one) was drawn: it lies still in the flat layer, has no buffer a plane
/// can show, or the topmost element over it drawn on the primary plane
/// (Smithay puts nothing on an overlay plane under one); otherwise no
/// plane was free or its buffer could not be made a framebuffer, or the
/// frame used none, the pointer being over a window (`no_overlay`).
fn why_drawn(id: &Id, dmabuf: bool, composed: &[Composed<'_>], scale: Scale<f64>, states: &RenderElementStates, no_overlay: bool) -> Why {
    let Some(at) = composed.iter().position(|e| e.id() == id) else {
        return Why { kind: "in the flat layer", over: None };
    };
    if !dmabuf {
        return Why { kind: "shm buffer", over: None };
    }
    let geometry = composed[at].geometry(scale);
    let on_plane = |e: &Composed<'_>| states.element_render_state(e.id().clone()).is_some_and(|s| s.presentation_state == Shown::ZeroCopy);
    match composed[..at].iter().find(|e| !on_plane(e) && e.geometry(scale).overlaps(geometry)) {
        Some(e) => Why { kind: e.label(), over: Some(e.geometry(scale)) },
        None if no_overlay => Why { kind: "the pointer over a window", over: None },
        None => Why { kind: "no free plane or no framebuffer", over: None },
    }
}

/// The dmabuf `surface` shows now, if its buffer is one.
fn dmabuf_of(surface: &WlSurface) -> Option<Dmabuf> {
    with_states(surface, dmabuf_in)
}

/// [`dmabuf_of`] for states already held — inside a walk of a surface tree,
/// which holds each surface's states while it visits it: `with_states` on
/// that surface there would wait on its own lock forever.
fn dmabuf_in(data: &SurfaceData) -> Option<Dmabuf> {
    let state = data.data_map.get::<RendererSurfaceStateUserData>()?.lock().ok()?;
    get_dmabuf(state.buffer()?).ok().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_reallocates_only_for_a_plane_it_could_have() {
        assert_eq!(Fate::Format.wants(), Some(Sent::Scanout), "kept off a plane by its format: learn the planes' formats");
        assert_eq!(Fate::Plane.wants(), Some(Sent::Scanout));
        assert_eq!(Fate::Refused.wants(), Some(Sent::Render), "the kernel refused even so: back to the default");
        assert_eq!(Fate::Drawn.wants(), None, "a menu over it for a moment changes nothing");
    }

    #[test]
    fn the_log_hears_of_changes_only() {
        let drawn = |why| Told { fate: Fate::Drawn, why: Some(why) };
        let plane = Told { fate: Fate::Plane, why: None };
        assert!(plane.worth_telling(None));
        assert!(!plane.worth_telling(Some(plane)), "every frame on a plane is not a line");
        assert!(drawn("glass").worth_telling(Some(plane)), "leaving the plane is");
        assert!(drawn("in the flat layer").worth_telling(None), "why a window is drawn is told once");
        assert!(!drawn("glass").worth_telling(Some(drawn("glass"))), "a tooltip moving over it is not");
        assert!(drawn("night tint").worth_telling(Some(drawn("glass"))));
    }
}
