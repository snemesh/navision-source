// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a frame's elements are drawn: with what lies still at the bottom of
//! the scene flattened into one layer (`docs/FRAME-ARCHITECTURE-RESEARCH.md`,
//! stage 3, «дерево слоёв»). [`Layered`], behind [`Compose`] ([`adapter`]),
//! draws the elements that move over a [`nova_render::Flat`] layer of the
//! rest ([`split`]), with the same pixels as every element drawn as built;
//! a frame of a window growing in or the control centre opening over a
//! desk costs one layer of the desk instead of all of them. The old
//! adapter that drew every element as built (`NOVA_SCENE=built`) is gone
//! (`docs/FRAME-PACING.md` 6l): every element as built is what [`Layered`]
//! falls back to, and what `NOVA_SCENE=compare` checks it against.

mod split;

use super::NovaElement;
use nova_render::{opaque_over, Flat, FlatElement, Occluded};
use smithay::{
    backend::renderer::{
        element::{Element, Id, RenderElementPresentationState, RenderElementState, RenderElementStates},
        gles::GlesRenderer,
    },
    utils::{Physical, Rectangle, Scale, Size},
};
use split::{Key, Split};

smithay::backend::renderer::element::render_elements! {
    /// An element a frame is drawn from: one of those built, or the flat
    /// layer with its damage stopped at what is opaque over it.
    pub Composed<='a, GlesRenderer>;
    Built=&'a NovaElement,
    Flat=Occluded<FlatElement>,
}

impl Composed<'_> {
    /// What kind of element it is, for the log.
    pub fn label(&self) -> &'static str {
        match self {
            Composed::Built(e) => e.label(),
            Composed::Flat(_) => "flat layer",
            #[allow(unreachable_patterns, reason = "the macro's hidden catch-all variant")]
            _ => "other",
        }
    }

    /// Whether it is a slice of a shell shadow ([`nova_render::Underlay::is_look`]).
    pub fn is_shadow(&self) -> bool {
        use nova_render::Underlay;
        matches!(self, Composed::Built(e) if e.is_look())
    }
}

smithay::backend::renderer::element::render_elements! {
    /// An element the flat layer is drawn from: one of those built, or the
    /// wallpaper with its damage stopped only at what is opaque over it in
    /// the layer ([`flattened`]).
    Flattened<='a, GlesRenderer>;
    Built=&'a NovaElement,
    Wall=Occluded<&'a nova_render::TextureElement>,
}

/// The elements under the cut (first = topmost) as the flat layer draws
/// them. The frame's wallpaper leaves out its damage under everything
/// opaque over it ([`crate::render::frame`]): under a window that moves
/// over the layer the layer would keep the wallpaper as it was, and show
/// it so once the window moved away — the frame learns of that move, the
/// layer does not. In the layer the wallpaper's damage stops only at what
/// is opaque in the layer itself.
fn flattened<'a>(under: &'a [NovaElement], scale: Scale<f64>) -> Vec<Flattened<'a>> {
    let walls = under.iter().position(|e| matches!(e, NovaElement::Wall(_))).unwrap_or(under.len());
    let opaque = opaque_over(&under[..walls], scale);
    under
        .iter()
        .map(|e| match e {
            NovaElement::Wall(w) => Flattened::Wall(Occluded::new(w.inner(), &opaque, scale)),
            e => Flattened::Built(e),
        })
        .collect()
}

/// The flat layer drew `under` by itself, and its states say each was drawn
/// that shows in the layer; one wholly under what is opaque over the layer
/// (`over`) was not seen on the output: its state says it was skipped, as
/// the frame's would have, so that presentation feedback and covered
/// windows ([`crate::frame::occlusion`]) see it so. Live, 2026-10-29: Claude
/// Desktop in the layer under a fullscreen terminal counted as drawn.
fn hidden_under(states: &mut RenderElementStates, under: &[NovaElement], over: &[Rectangle<i32, Physical>], scale: Scale<f64>) {
    for e in under {
        let Some(state) = states.states.get_mut(e.id()) else { continue };
        if e.geometry(scale).subtract_rects(over.iter().copied()).is_empty() {
            *state = RenderElementState { visible_area: 0, presentation_state: RenderElementPresentationState::Skipped };
        }
    }
}

/// What a frame is drawn from, and how the elements in its flat layer
/// were drawn there (to be told to their clients with the frame's own).
pub struct Composition<'a> {
    pub elements: Vec<Composed<'a>>,
    pub flat: Option<RenderElementStates>,
}

/// A frame's render `states` with those of its `flat` layer: a client
/// drawn only there is shown all the same.
pub fn merge(flat: Option<RenderElementStates>, states: &mut RenderElementStates) {
    for (id, state) in flat.into_iter().flat_map(|f| f.states) {
        states.states.entry(id).or_insert(state);
    }
}

/// How the elements of a frame are drawn.
pub trait Compose {
    /// What a frame of `elements` (first = topmost; the scene's from
    /// `scene`) on an output of `size` physical px at `scale`, over
    /// `clear`, is drawn from.
    fn compose<'a>(&mut self, renderer: &mut GlesRenderer, elements: &'a [NovaElement], scene: usize, size: Size<i32, Physical>, scale: f64, clear: [f32; 4]) -> Composition<'a>;
}

/// What moves, over a flat layer of what lies still under it.
#[derive(Default)]
pub struct Layered {
    split: Split,
    flat: Option<Flat>,
}

impl Compose for Layered {
    fn compose<'a>(&mut self, renderer: &mut GlesRenderer, elements: &'a [NovaElement], scene: usize, size: Size<i32, Physical>, scale: f64, clear: [f32; 4]) -> Composition<'a> {
        let s = Scale::from(scale);
        let scene = scene.min(elements.len());
        let keys: Vec<(Id, Key)> = elements[scene..].iter().map(|e| (e.id().clone(), Key { commit: e.current_commit(), geometry: e.geometry(s), alpha: e.alpha().to_bits() })).collect();
        let n = self.split.next(&keys, size.w.max(0) as u64 * size.h.max(0) as u64);
        let built = || Composition { elements: elements.iter().map(Composed::Built).collect(), flat: None };
        if n == 0 {
            return built();
        }
        if self.flat.as_ref().is_none_or(|f| !f.fits(size, scale)) {
            match Flat::new(renderer, size, scale) {
                Ok(f) => self.flat = Some(f),
                Err(err) => {
                    tracing::warn!(?err, "no flat layer: every element drawn");
                    return built();
                }
            }
        }
        let cut = elements.len() - n;
        let under = flattened(&elements[cut..], s);
        let flat = self.flat.as_mut().expect("made above");
        match flat.draw(renderer, &under, clear) {
            Ok((layer, mut states)) => {
                let mut out: Vec<Composed<'a>> = elements[..cut].iter().map(Composed::Built).collect();
                // What changed in the layer under a window over it is not
                // seen: as the wallpaper's damage in a frame as built
                // ([`crate::render::frame`]), the layer's stops there, or a
                // drift step under still windows redrew them all (headless
                // idle, «Файлы» and a terminal: 0.95 → 1.44 Mp a frame,
                // GPU 0.85 → 1.24 ms, `docs/FRAME-PACING.md` 6i).
                let over = opaque_over(&elements[..cut], s);
                hidden_under(&mut states, &elements[cut..], &over, s);
                out.push(Composed::Flat(Occluded::new(layer, &over, s)));
                Composition { elements: out, flat: Some(states) }
            }
            Err(err) => {
                tracing::warn!(?err, "the flat layer failed: every element drawn");
                self.flat = None;
                built()
            }
        }
    }
}

/// The adapter the frames of an output use: [`Layered`], since the
/// frames over the flat layer proved the same as built on every frame of
/// every transition `check-hitch` drives, to a unit of one channel where
/// drawing by damage rounds anyway (`docs/FRAME-PACING.md` 6f), and cost no
/// more. `NOVA_SCENE=compare` (a headless run that checks each frame
/// against the frames as built, `backend/headless/compare.rs`) draws over
/// the layer too.
pub fn adapter() -> Box<dyn Compose> {
    Box::new(Layered::default())
}
