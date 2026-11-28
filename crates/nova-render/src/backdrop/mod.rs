// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frosted glass over what was drawn under it ([`Prim::Backdrop`]): the
//! elements under the glass drawn again into a texture, shrunk by halves,
//! blurred along each axis and drawn back with rounded corners, richer
//! colour and, for Liquid Glass, its edge bent like a lens. The blur is
//! kept while nothing under the glass changes. A pane that stood a few
//! frames is also finished once into a picture of its own size
//! ([`Backdrop::finished`]): glass under a window that draws anew (a list
//! that scrolls) is then a copy, not the rounding, colour and lens again.
//! A change under a part of the glass makes only that part again
//! ([`partial`]), and the glass tells the damage tracker only that part.
//!
//! [`Prim::Backdrop`]: nova_paint::Prim::Backdrop

use crate::{snap_rect, Clipped, Sharp, TextureElement};
use nova_anim::RectF;
use nova_paint::BackdropStyle;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{texture::TextureRenderElement, Element, Id, Kind, RenderElement},
            gles::{ffi, GlesError, GlesRenderer, GlesTarget, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType},
            utils::{CommitCounter, DamageBag},
            Bind, Color32F, Frame, Offscreen, Renderer, Texture,
        },
    },
    utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, Transform},
};
use std::collections::HashMap;

use crate::texture_chain as chain;
mod damaged;
mod glsl;
mod hold;
mod partial;
mod plan;
mod share;
mod veil;

pub use damaged::Damaged;
pub use hold::Hold;
use veil::veil;

use glsl::{BLUR, COPY, FINISH};
use partial::Regions;
use plan::Plan;

/// The glass drawn: its blurred backdrop, rounded off.
pub type BackdropElement = Clipped<Sharp<Damaged>>;

/// A backdrop nobody drew for this many frames lets go of its texture.
const EVICT_AFTER_FRAMES: u64 = 240;
/// The most backdrops kept at once; past it, the one drawn longest ago goes.
const MAX_KEPT: usize = 64;
/// The most pixels of finished panes kept at once (4 bytes each): a 4K
/// screen and a half, so a window over all of it and the shell's glass
/// fit. Past it, the other panes are drawn as they are made.
const MAX_FINISHED_PX: i64 = 12_000_000;
/// A pane is finished only once it stood this many frames unchanged: one
/// made again more often (over a wallpaper that drifts, a window that
/// moves) would pay for a finish it is not drawn from.
const FINISH_AFTER_FRAMES: u64 = 2;
/// The least shrink, physical px per texel, what is under glass may be
/// drawn again at for the glass to share a blur of the whole screen
/// ([`Backdrop::shares_well`]).
const MIN_SHARED_PRE: i32 = 2;
/// How many makes in part a pane remembers the damage of: a frame drawn
/// into a buffer older than that redraws all of the glass, as smithay does
/// for a surface's damage (`MAX_DAMAGE_AGE`). Buffers are reused after
/// 2–4 frames; only a capture's own older buffer pays the whole pane.
const DAMAGE_KEPT: usize = 4;

/// What glass needs to know of an element under it besides how to draw it.
pub trait Underlay: RenderElement<GlesRenderer> {
    /// A look of a shape that may dissolve into another (a window's
    /// shadow lit by focus), not the shape itself: while looks change the
    /// glass over them is held ([`Backdrop::hold`]).
    fn is_look(&self) -> bool {
        false
    }
}

/// Plain colour: a shape, never a look (benchmarks lay windows of it).
impl Underlay for smithay::backend::renderer::element::solid::SolidColorRenderElement {}

/// An element under glass: its id, commit, place, opacity, and whether it
/// is a look ([`Underlay::is_look`]).
type Under = (Id, CommitCounter, Rectangle<i32, Physical>, u32, bool);

/// What a kept backdrop was made from: the plan, the style and every
/// element under it as it was.
#[derive(PartialEq)]
struct Sig {
    plan: Plan,
    style: [f32; 8],
    under: Vec<Under>,
}

impl Sig {
    /// Glass of `style` at `rect` over those of `under` it lies over (back
    /// to front): them, and what a backdrop made of them is made of.
    fn of<'a, E: Underlay + 'a>(under: impl IntoIterator<Item = &'a E>, rect: RectF, style: &BackdropStyle, s: Scale<f64>) -> (Vec<&'a E>, Sig) {
        let plan = Plan::new(rect, style.blur, s.x);
        let under: Vec<&E> = under.into_iter().filter(|e| e.geometry(s).overlaps(plan.area)).collect();
        let g = style.ground.premultiplied();
        let sig = Sig {
            plan,
            style: [style.radius, style.blur, style.saturate, g[0], g[1], g[2], g[3], style.lens],
            under: under.iter().map(|e| (e.id().clone(), e.current_commit(), e.geometry(s), e.alpha().to_bits(), e.is_look())).collect(),
        };
        (under, sig)
    }

    /// Whether a backdrop made from `self` still shows what `now` (of
    /// `under`) would: the same glass over the same elements, any of them
    /// changed since only outside the area drawn again (a window under
    /// the edge of a bar that printed a line far below it).
    #[cfg(test)]
    fn still<E: Element>(&self, now: &Sig, under: &[&E], scale: Scale<f64>) -> bool {
        self.changed(now, under, scale).is_some_and(|d| d.iter().all(|d| !d.overlaps(now.plan.area)))
    }

    /// Where the elements under the glass changed since `self` (physical
    /// px, on the output), when `now` (of `under`) is the same glass over
    /// the same elements where they were; `None` when it is not.
    fn changed<E: Element>(&self, now: &Sig, under: &[&E], scale: Scale<f64>) -> Option<Vec<Rectangle<i32, Physical>>> {
        if self.plan != now.plan || self.style != now.style || self.under.len() != now.under.len() || under.len() != now.under.len() {
            return None;
        }
        let mut damage = Vec::new();
        for ((was, is), e) in self.under.iter().zip(&now.under).zip(under) {
            if (&was.0, was.2, was.3) != (&is.0, is.2, is.3) {
                return None;
            }
            if was.1 != is.1 {
                damage.extend(e.damage_since(scale, Some(was.1)).iter().map(|d| Rectangle::new(d.loc + is.2.loc, d.size)));
            }
        }
        Some(damage)
    }
}

struct Kept {
    sig: Sig,
    texture: GlesTexture,
    /// The blur's steps of the last make, for the next one to draw into.
    steps: Vec<GlesTexture>,
    /// The pane finished from `texture` at its own size ([`FINISH`]),
    /// once it was kept a frame unchanged: drawn as it is from then on,
    /// while its [`veil()`] is the same (a window's frame lit by focus
    /// changes its veil, not its blur).
    finished: Option<(GlesTexture, [f32; 8])>,
    /// The veil it was last shown with on the screen ([`Kept::shows`]).
    veil: Option<[f32; 8]>,
    /// The frame it was made in.
    made: u64,
    /// Renewed with every whole make, so the damage tracker redraws the
    /// glass; a make in part keeps it and tells what it drew anew.
    id: Id,
    damage: DamageBag<i32, Physical>,
    used: u64,
    /// Held as it moved with the glass ([`hold::Held::Moved`]): its
    /// signature tells where it is, not what it shows, so it is made
    /// again once the hold ends.
    moved: bool,
    /// As the blur of a whole screen shared by moving glass ([`share`]):
    /// how many frames after its make a stale one waits to be made again.
    reshare: share::Wait,
}

impl Kept {
    /// It is shown on the screen with `veil`: a change of its veil is
    /// damage where the veil was and is ([`veil::changed`], #1705).
    fn shows(&mut self, veil: [f32; 8]) {
        let changed = veil::changed(self.veil, veil);
        if !changed.is_empty() {
            self.damage.add(changed);
        }
        self.veil = Some(veil);
    }
}

/// Blur programs and the backdrops made lately, by their prims' ids.
pub struct Backdrop {
    blur: GlesTexProgram,
    finish: GlesTexProgram,
    copy: GlesTexProgram,
    kept: HashMap<String, Kept>,
    frame: u64,
    /// Backdrops made anew since [`Backdrop::made`] was last asked.
    makes: u64,
    /// Of those, made again in part ([`Backdrop::parts`]).
    parts: u64,
    /// The framebuffer a backdrop's steps are drawn through ([`chain`]).
    fbo: ffi::types::GLuint,
    /// What may change under kept glass while it is held ([`Backdrop::hold`]).
    hold: Hold,
}

impl Backdrop {
    pub fn new(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        use UniformType::*;
        let n = UniformName::new;
        let blur = renderer.compile_custom_texture_shader(BLUR, &[n("dir", _2f), n("sigma", _1f), n("reach", _1f)])?;
        let finish = renderer.compile_custom_texture_shader(
            FINISH,
            &[n("inner", _4f), n("clip_size", _2f), n("clip_radius", _1f), n("satur", _1f), n("lens", _1f), n("veil", _4f), n("veil_box", _4f)],
        )?;
        let copy = renderer.compile_custom_texture_shader(COPY, &[])?;
        let fbo = chain::framebuffer(renderer)?;
        Ok(Self { blur, finish, copy, kept: HashMap::new(), frame: 0, makes: 0, parts: 0, fbo, hold: Hold::default() })
    }

    /// Call once per rendered frame: backdrops nobody drew lately go.
    pub fn end_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.kept.retain(|_, k| frame - k.used < EVICT_AFTER_FRAMES);
    }

    /// Let every kept backdrop go now, not [`EVICT_AFTER_FRAMES`] later:
    /// glass is drawn without its blur from here on (the GPU could not
    /// carry it), and its textures are only memory of that GPU.
    pub fn forget(&mut self) {
        self.kept.clear();
    }

    /// How many backdrops are kept, and how many of them were made anew
    /// since the last call (for profiles and tests).
    pub fn made(&mut self) -> (usize, u64) {
        (self.kept.len(), std::mem::take(&mut self.makes))
    }

    /// What may change under kept glass while it keeps showing what it
    /// did ([`hold`]):
    /// - `looks`: a frame lit or dimmed by focus changes its fill and
    ///   dissolves its shadow every frame for 150 ms, and the glass of the
    ///   windows over it, made anew for each, cost 4–9 ms a frame at 4K
    ///   on the iGPU — for a change of a few percent seen through a blur;
    /// - `moves`: a desktop sliding takes its windows with their glass,
    ///   and glass over a window made again each frame cost 5 ms a frame;
    ///   moved along with it, it shows the same shapes where they are;
    /// - `poses`: a window coming in grows and fades in, a closed one's
    ///   picture shrinks away; its glass and the glass over it (the bar,
    ///   the dock) were made again each frame, 3–4.5 ms at 4K.
    ///
    /// Held glass is made again once the hold ends. A shape raised over
    /// the glass, gone from under it or moving its own way makes it again
    /// at once.
    pub fn hold(&mut self, hold: Hold) {
        self.hold = hold;
    }

    /// How many backdrops were made again only in part since the last
    /// call ([`partial`]; counted in [`Backdrop::made`] too).
    pub fn parts(&mut self) -> u64 {
        std::mem::take(&mut self.parts)
    }

    /// Every backdrop is made again the next time it is drawn, as if what
    /// is under it had changed: what a benchmark of the pass needs.
    pub fn stale(&mut self) {
        for k in self.kept.values_mut() {
            k.finished = None;
            k.sig.under.clear();
            k.sig.under.push((Id::new(), CommitCounter::default(), Rectangle::default(), 0, false));
        }
    }

    /// The glass `id` at `rect` (logical px at `scale`) over `under`, the
    /// elements drawn before it, back to front; `None` if the GPU failed.
    pub fn element<'a, E: Underlay + 'a>(
        &mut self,
        renderer: &mut GlesRenderer,
        under: impl IntoIterator<Item = &'a E>,
        id: &str,
        rect: RectF,
        style: &BackdropStyle,
        scale: f64,
    ) -> Option<BackdropElement> {
        let made = self.keep(renderer, under, id, rect, style, scale, true)?;
        let kept = self.kept.get_mut(id)?;
        let veiled = veil(rect, style, scale);
        kept.shows(veiled);
        if let Some((texture, _)) = kept.finished.clone().filter(|(_, v)| !made && style.alpha >= 1.0 && *v == veiled) {
            // Where the glass is now: held glass is fitted to it.
            return Some(pictured(renderer, &self.copy, kept, texture, snap_rect(rect, scale), style, scale));
        }
        let src = kept.sig.plan.src();
        Some(shown(renderer, &self.finish, kept, src, rect, style, scale))
    }

    /// The pane `id` at `rect` as it was last made, finished once and
    /// drawn as a picture of itself from then on, by this and by
    /// [`Backdrop::element`] while it is kept: the same pixels, for the cost
    /// of a copy. `None` while it fades, if it is not kept at `rect` or was
    /// made in the last [`FINISH_AFTER_FRAMES`] frames, if finished panes
    /// take all the room ([`MAX_FINISHED_PX`]) or if the GPU failed; the
    /// caller then keeps it as it is.
    ///
    /// Only for a pane whose backdrop still shows what is under it: the
    /// caller knows nothing changed under it since it was drawn (glass
    /// under a list that scrolls).
    pub fn finished(&mut self, renderer: &mut GlesRenderer, id: &str, rect: RectF, style: &BackdropStyle, scale: f64) -> Option<BackdropElement> {
        if style.alpha < 1.0 {
            return None;
        }
        let room = MAX_FINISHED_PX - self.kept.values().filter_map(|k| k.finished.as_ref()).map(|(t, _)| i64::from(t.size().w) * i64::from(t.size().h)).sum::<i64>();
        let veiled = veil(rect, style, scale);
        let kept = self.kept.get_mut(id)?;
        let plan = kept.sig.plan;
        if plan != Plan::new(rect, style.blur, scale) {
            return None;
        }
        kept.shows(veiled);
        if kept.finished.as_ref().is_some_and(|(_, v)| *v != veiled) {
            kept.finished = None;
        }
        if kept.finished.is_none() {
            if !may_finish(self.frame, kept.made, i64::from(plan.glass.size.w) * i64::from(plan.glass.size.h), room) {
                return None;
            }
            match finish(renderer, &self.finish, kept, rect, style, scale) {
                Ok(t) => kept.finished = Some((t, veiled)),
                Err(err) => {
                    tracing::warn!(?err, id, "finishing glass failed");
                    return None;
                }
            }
        }
        kept.used = self.frame;
        let (texture, _) = kept.finished.clone()?;
        Some(pictured(renderer, &self.copy, kept, texture, plan.glass, style, scale))
    }

    /// Whether glass of `style` may show its part of a blur of a whole
    /// screen ([`Backdrop::within`]): its blur is wide enough that what is
    /// under it is drawn again at a quarter of its size or less. A lens's
    /// light blur is drawn whole: a blur of all of a 4K screen at that size
    /// is 27 ms of the iGPU, more than many frames of its own small one.
    pub fn shares_well(style: &BackdropStyle, scale: f64) -> bool {
        Plan::new(RectF::new(0.0, 0.0, 1.0, 1.0), style.blur, scale).pre() >= MIN_SHARED_PRE
    }

    /// Whether the glass `id` kept from an earlier frame would lie over the
    /// same shapes where they were (its looks aside): what it lies over
    /// stands still while the glass itself may move ([`Backdrop::within`]).
    /// `false` when none is kept.
    pub fn still_under<'a, E: Underlay + 'a>(&self, under: impl IntoIterator<Item = &'a E>, id: &str, scale: f64) -> bool {
        let Some(k) = self.kept.get(id) else { return false };
        let s = Scale::from(scale);
        let now = under.into_iter().filter(|e| !e.is_look() && e.geometry(s).overlaps(k.sig.plan.area)).map(|e| (e.id().clone(), e.geometry(s)));
        let was = k.sig.under.iter().filter(|u| !u.4).map(|u| (u.0.clone(), u.2));
        was.eq(now)
    }

    /// The part at `rect` of one backdrop over all of `whole`, made of
    /// `under` and kept by what it is made of: glass moving over what
    /// stands still (a window on a sliding desktop, over the wallpaper)
    /// shows what is under it where it is now without a blur of its own,
    /// and every pane of a style shares that one. It is kept as any
    /// backdrop: the next slide over the same wallpaper starts without a
    /// blur of the whole screen.
    /// `None` if the GPU failed.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what is under it, where, and the output's scale
    pub fn within<'a, E: Underlay + 'a>(
        &mut self,
        renderer: &mut GlesRenderer,
        under: impl IntoIterator<Item = &'a E>,
        whole: RectF,
        rect: RectF,
        style: &BackdropStyle,
        scale: f64,
    ) -> Option<BackdropElement> {
        let (id, shared) = whole_of(whole, style);
        // Never in part: its panes are parts of it, each with damage of its own.
        self.keep(renderer, under, &id, whole, &shared, scale, false)?;
        let kept = self.kept.get_mut(&id)?;
        let src = kept.sig.plan.src_of(snap_rect(rect, scale));
        Some(shown(renderer, &self.finish, kept, src, rect, style, scale))
    }

    /// The backdrop `id` made (`true`), or kept if it still shows what is
    /// under it; made again only where that changed when `in_part`
    /// ([`partial`]); `None` if the GPU failed.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what is under it, what, where, the output's scale, and whether in part
    fn keep<'a, E: Underlay + 'a>(
        &mut self,
        renderer: &mut GlesRenderer,
        under: impl IntoIterator<Item = &'a E>,
        id: &str,
        rect: RectF,
        style: &BackdropStyle,
        scale: f64,
        in_part: bool,
    ) -> Option<bool> {
        let s = Scale::from(scale);
        let (under, sig) = Sig::of(under, rect, style, s);
        let plan = sig.plan;
        let g = style.ground.premultiplied();
        let frame = self.frame;
        if let Some(k) = self.kept.get_mut(id) {
            match hold::held(self.hold, &k.sig, &sig) {
                hold::Held::Looks => {
                    k.used = frame;
                    return Some(false);
                }
                hold::Held::Moved => {
                    (k.sig, k.used, k.moved) = (sig, frame, true);
                    return Some(false);
                }
                hold::Held::No => {}
            }
        }
        // Held glass that moved shows nothing it can be brought up to date from.
        let changed = self.kept.get(id).filter(|k| !k.moved).and_then(|k| k.sig.changed(&sig, &under, s));
        let why = why_made(self.kept.get(id), &sig, changed.is_some());
        if let (Some(k), Some(damage)) = (self.kept.get_mut(id), changed) {
            if damage.iter().all(|d| !d.overlaps(plan.area)) {
                // Later changes are counted from these commits.
                k.sig = sig;
                k.used = frame;
                return Some(false);
            }
            // A part changed: made again there, if that is worth it.
            if let Some(regions) = Regions::of(&plan, &damage).filter(|_| in_part && partial::fits(k, &plan)) {
                match partial::remake(renderer, &self.blur, self.fbo, k, &under, &plan, Color32F::new(g[0], g[1], g[2], 1.0), s, &regions) {
                    Ok(()) => {
                        k.damage.add(regions.shown(&plan, style.lens * scale as f32));
                        (k.sig, k.used, k.made, k.finished) = (sig, frame, frame, None);
                        self.makes += 1;
                        self.parts += 1;
                        return Some(true);
                    }
                    // Made whole below.
                    Err(err) => tracing::warn!(?err, id, "backdrop in part failed"),
                }
            }
        }
        // Why a pane is made whole: what to keep it from next (`RUST_LOG=nova_render::backdrop=trace`).
        tracing::trace!(id, frame, px = plan.area.size.w as i64 * plan.area.size.h as i64, why, "backdrop made whole");
        let steps = self.kept.get_mut(id).map(|k| std::mem::take(&mut k.steps)).unwrap_or_default();
        let (texture, steps) = match self.make(renderer, &under, &plan, Color32F::new(g[0], g[1], g[2], 1.0), s, steps) {
            Ok(t) => t,
            Err(err) => {
                tracing::warn!(?err, id, "backdrop failed");
                return None;
            }
        };
        self.makes += 1;
        if self.kept.len() >= MAX_KEPT && !self.kept.contains_key(id) {
            let oldest = self.kept.iter().min_by_key(|(_, k)| k.used).map(|(id, _)| id.clone());
            oldest.map(|id| self.kept.remove(&id));
        }
        let reshare = self.kept.get(id).map(|k| k.reshare).unwrap_or_default();
        self.kept.insert(id.to_owned(), Kept { sig, texture, steps, finished: None, veil: None, made: frame, id: Id::new(), damage: DamageBag::new(DAMAGE_KEPT), used: frame, moved: false, reshare });
        Some(true)
    }

    /// The backdrop last made for `id`, drawn again at `rect` if it is as
    /// big: a picture of glass as it is on the screen (a window taken with
    /// its frame). `None` if there is none of that size.
    pub fn again(&mut self, renderer: &mut GlesRenderer, id: &str, rect: RectF, style: &BackdropStyle, scale: f64) -> Option<BackdropElement> {
        let kept = self.kept.get_mut(id)?;
        let glass = snap_rect(rect, scale);
        if glass.size != kept.sig.plan.glass.size {
            return None;
        }
        kept.used = self.frame;
        // As the screen shows it: finished, if it is, with the veil where
        // the picture has it.
        let veiled = veil(rect, style, scale);
        if let Some((texture, _)) = kept.finished.clone().filter(|(_, v)| style.alpha >= 1.0 && *v == veiled) {
            return Some(pictured(renderer, &self.copy, kept, texture, glass, style, scale));
        }
        let src = kept.sig.plan.src();
        Some(shown(renderer, &self.finish, kept, src, rect, style, scale))
    }

    /// Whether [`Backdrop::again`] can draw `id` at `rect`: one is kept,
    /// and it is as big.
    pub fn fits(&self, id: &str, rect: RectF, scale: f64) -> bool {
        self.kept.get(id).is_some_and(|k| k.sig.plan.glass.size == snap_rect(rect, scale).size)
    }

    /// Draw `under` again over `ground`, shrink it and blur it: the
    /// texture, and the steps on the way to draw the next one into
    /// (`steps`, from the last time, are drawn into if they fit).
    fn make<E: RenderElement<GlesRenderer>>(
        &self,
        renderer: &mut GlesRenderer,
        under: &[&E],
        plan: &Plan,
        ground: Color32F,
        scale: Scale<f64>,
        steps: Vec<GlesTexture>,
    ) -> Result<(GlesTexture, Vec<GlesTexture>), GlesError> {
        let mut spare = steps.into_iter();
        let area = plan.area;
        let pre = plan.pre();
        let drawn = (area.size.w / pre, area.size.h / pre);
        // Halves, each texel the mean of four, down to the blur's size.
        let mut halves = Vec::new();
        let mut px = drawn;
        while px.0 > plan.low().0 {
            px = (px.0 / 2, px.1 / 2);
            halves.push(px);
        }
        let first = sized(renderer, spare.next(), drawn)?;
        let halved = halves.iter().map(|&px| sized(renderer, spare.next(), px)).collect::<Result<Vec<_>, _>>()?;
        let across = sized(renderer, spare.next(), px)?;
        // The last step is drawn into a new texture: the one shown until now
        // may still be drawn from.
        let mut done = sized(renderer, None, px)?;
        let (w, h) = (px.0 as f32, px.1 as f32);
        let blur = |dir: (f32, f32)| [Uniform::new("dir", dir), Uniform::new("sigma", plan.sigma), Uniform::new("reach", plan.reach)];
        {
            // One frame for it all, bound to the texture nothing reads in it
            // (a bound target is locked for writing), at the size of what is
            // drawn under the glass: every step goes through our framebuffer.
            let size: Size<i32, Physical> = drawn.into();
            let last = done.clone();
            let mut fb = renderer.bind(&mut done)?;
            let mut frame = renderer.render(&mut fb, size, Transform::Normal)?;
            let all = Rectangle::from_size(size);
            chain::target(&mut frame, self.fbo, &first, drawn)?;
            frame.clear(ground, &[all])?;
            for e in under {
                let dst = plan.place(e.geometry(scale));
                let Some(mut damage) = dst.intersection(all) else { continue };
                damage.loc -= dst.loc;
                e.draw(&mut frame, e.src(), dst, &[damage], &[])?;
            }
            let mut from = (&first, drawn);
            for (to, &to_px) in halved.iter().zip(&halves) {
                chain::step(&mut frame, all, self.fbo, from.0, from.1, to, to_px, None, &[], None)?;
                from = (to, to_px);
            }
            chain::step(&mut frame, all, self.fbo, from.0, from.1, &across, px, Some(&self.blur), &blur((1.0 / w, 0.0)), None)?;
            chain::step(&mut frame, all, self.fbo, &across, px, &last, px, Some(&self.blur), &blur((0.0, 1.0 / h)), None)?;
            chain::detach(&mut frame, self.fbo)?;
            frame.finish().map(|_| ())?;
        }
        let mut used = vec![first];
        used.extend(halved);
        used.push(across);
        Ok((done, used))
    }
}

/// Why the backdrop kept as `kept` is made whole over `now`: the profile
/// counts makes, this tells which kind to keep it from next. `same_shapes`:
/// the same shapes are under it where they were ([`Sig::changed`]).
fn why_made(kept: Option<&Kept>, now: &Sig, same_shapes: bool) -> &'static str {
    match kept {
        None => "new",
        Some(k) if k.moved => "held as moved",
        Some(k) if k.sig.plan != now.plan => "glass moved",
        Some(k) if k.sig.style != now.style => "style",
        Some(k) if !same_shapes && reordered(&k.sig, now) => "order under",
        Some(k) if !same_shapes && looks_only(&k.sig, now) => "looks under",
        Some(_) if !same_shapes => "shapes under",
        Some(_) => "changed under",
    }
}

/// The same elements where they were, in another order (a window raised).
fn reordered(was: &Sig, now: &Sig) -> bool {
    was.under.len() == now.under.len() && was.under.iter().all(|u| now.under.iter().any(|n| n.0 == u.0 && n.2 == u.2))
}

/// The same shapes where they were, only looks among them changed (a frame
/// lit by focus, its shadow deepened): new looks, not new shapes.
fn looks_only(was: &Sig, now: &Sig) -> bool {
    let shapes = |s: &Sig| s.under.iter().filter(|u| !u.4).map(|u| (u.0.clone(), u.2)).collect::<Vec<_>>();
    shapes(was) == shapes(now)
}

/// The id and the style of the one backdrop over all of `whole` that
/// glass of `style` shares ([`Backdrop::within`]): corners, the lens and
/// the fade are each pane's own, the blur is shared.
fn whole_of(whole: RectF, style: &BackdropStyle) -> (String, BackdropStyle) {
    let g = style.ground.premultiplied();
    let id = format!("within {:?}", [whole.x, whole.y, whole.w, whole.h, style.blur, style.saturate, g[0], g[1], g[2], g[3]].map(f32::to_bits));
    (id, BackdropStyle { radius: 0.0, lens: 0.0, alpha: 1.0, ..*style })
}

/// The part `src` (its texels) of the backdrop `kept` drawn with its glass
/// at `glass` (physical px).
fn shown(renderer: &mut GlesRenderer, finish: &GlesTexProgram, kept: &Kept, src: Rectangle<f64, Buffer>, rect: RectF, style: &BackdropStyle, scale: f64) -> BackdropElement {
    let glass = snap_rect(rect, scale);
    let size: Size<i32, Logical> = glass.size.to_f64().to_logical(scale).to_i32_round();
    let src_logical = Rectangle::<f64, Logical>::new((src.loc.x, src.loc.y).into(), (src.size.w, src.size.h).into());
    let elem = TextureRenderElement::from_static_texture(
        kept.id.clone(),
        renderer.context_id(),
        (glass.loc.x as f64, glass.loc.y as f64),
        kept.texture.clone(),
        1,
        Transform::Normal,
        // Fading: the same backdrop, less of it (no need to make it again).
        (style.alpha < 1.0).then_some(style.alpha.max(0.0)),
        Some(src_logical),
        Some(size),
        None,
        Kind::Unspecified,
    );
    let radius = style.radius * scale as f32;
    let uniforms = finish_uniforms(kept, src, glass, style, veil(rect, style, scale), scale);
    // Drawn on an opaque ground: what is under it need not be drawn (the
    // clip leaves out the corners).
    let elem = Damaged::new(elem, kept.damage.snapshot(), glass.size);
    Clipped::inside(Sharp::backdrop(elem, glass), finish.clone(), uniforms, Rectangle::from_size(glass.size), radius.ceil() as i32)
}

/// Whether a pane of `px` pixels made in frame `made` is finished in frame
/// `now`, with room for `room` more pixels of finished panes.
fn may_finish(now: u64, made: u64, px: i64, room: i64) -> bool {
    now.saturating_sub(made) >= FINISH_AFTER_FRAMES && px <= room
}

/// The uniforms of [`FINISH`] for the part `src` (texels) of `kept`'s
/// backdrop drawn as glass at `glass` (physical px).
fn finish_uniforms(kept: &Kept, src: Rectangle<f64, Buffer>, glass: Rectangle<i32, Physical>, style: &BackdropStyle, veil: [f32; 8], scale: f64) -> Vec<Uniform<'static>> {
    let (lw, lh) = kept.sig.plan.low();
    let inner = (src.loc.x / lw as f64, src.loc.y / lh as f64, (src.loc.x + src.size.w) / lw as f64, (src.loc.y + src.size.h) / lh as f64);
    vec![
        Uniform::new("inner", (inner.0 as f32, inner.1 as f32, inner.2 as f32, inner.3 as f32)),
        Uniform::new("clip_size", (glass.size.w as f32, glass.size.h as f32)),
        Uniform::new("clip_radius", style.radius * scale as f32),
        Uniform::new("satur", style.saturate),
        Uniform::new("lens", style.lens * scale as f32),
        Uniform::new("veil", (veil[0], veil[1], veil[2], veil[3])),
        Uniform::new("veil_box", (veil[4], veil[5], veil[6], veil[7])),
    ]
}



/// The pane of `kept` finished into a texture of its own size: what
/// [`shown`] draws of it on the screen, pixel for pixel.
fn finish(renderer: &mut GlesRenderer, program: &GlesTexProgram, kept: &Kept, rect: RectF, style: &BackdropStyle, scale: f64) -> Result<GlesTexture, GlesError> {
    let plan = &kept.sig.plan;
    let (src, glass) = (plan.src(), plan.glass);
    let uniforms = finish_uniforms(kept, src, glass, style, veil(rect, style, scale), scale);
    target(renderer, None, (glass.size.w, glass.size.h), |renderer, fb, size| {
        let mut frame = renderer.render(fb, size, Transform::Normal)?;
        let all = Rectangle::from_size(size);
        frame.clear(Color32F::TRANSPARENT, &[all])?;
        frame.render_texture_from_to(&kept.texture, src, all, &[all], &[], Transform::Normal, 1.0, Some(program), &uniforms)?;
        frame.finish().map(|_| ())
    })
}

/// The finished pane `texture` of `kept` drawn 1:1 at `glass` (physical px).
fn pictured(renderer: &mut GlesRenderer, copy: &GlesTexProgram, kept: &Kept, texture: GlesTexture, glass: Rectangle<i32, Physical>, style: &BackdropStyle, scale: f64) -> BackdropElement {
    let size: Size<i32, Logical> = glass.size.to_f64().to_logical(scale).to_i32_round();
    let src = Rectangle::<f64, Logical>::from_size((glass.size.w as f64, glass.size.h as f64).into());
    // The same id as the pane [`shown`] draws: the same pixels, nothing to redraw.
    let elem = TextureRenderElement::from_static_texture(kept.id.clone(), renderer.context_id(), (glass.loc.x as f64, glass.loc.y as f64), texture, 1, Transform::Normal, None, Some(src), Some(size), None, Kind::Unspecified);
    let radius = style.radius * scale as f32;
    let elem = Damaged::new(elem, kept.damage.snapshot(), glass.size);
    Clipped::inside(Sharp::backdrop(elem, glass), copy.clone(), Vec::new(), Rectangle::from_size(glass.size), radius.ceil() as i32)
}

/// `reuse`, if it is `px` pixels, or a new texture, with `draw` run into it.
fn target(
    renderer: &mut GlesRenderer,
    reuse: Option<GlesTexture>,
    px: (i32, i32),
    draw: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>, Size<i32, Physical>) -> Result<(), GlesError>,
) -> Result<GlesTexture, GlesError> {
    let mut texture = sized(renderer, reuse, px)?;
    {
        let size = texture.size();
        let mut fb = renderer.bind(&mut texture)?;
        draw(renderer, &mut fb, (size.w, size.h).into())?;
    }
    Ok(texture)
}

/// `reuse`, if it is `px` pixels, or a new texture of them.
fn sized(renderer: &mut GlesRenderer, reuse: Option<GlesTexture>, px: (i32, i32)) -> Result<GlesTexture, GlesError> {
    let size: Size<i32, Buffer> = (px.0.max(1), px.1.max(1)).into();
    match reuse.filter(|t| t.size() == size) {
        Some(t) => Ok(t),
        None => renderer.create_buffer(Fourcc::Abgr8888, size),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::utils::DamageSet;

    /// A window 400 × 300 at (0, 100), its last change at `damage`.
    struct Window {
        id: Id,
        commit: CommitCounter,
        damage: Rectangle<i32, Physical>,
    }

    impl Element for Window {
        fn id(&self) -> &Id {
            &self.id
        }
        fn current_commit(&self) -> CommitCounter {
            self.commit
        }
        fn src(&self) -> Rectangle<f64, Buffer> {
            Rectangle::from_size((400.0, 300.0).into())
        }
        fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
            Rectangle::new((0, 100).into(), (400, 300).into())
        }
        fn damage_since(&self, _: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
            if commit == Some(self.commit) { DamageSet::default() } else { DamageSet::from_slice(&[self.damage]) }
        }
    }

    fn sig(plan: Plan, w: &Window) -> Sig {
        let s = Scale::from(1.0);
        Sig { plan, style: [0.0; 8], under: vec![(w.id.clone(), w.current_commit(), w.geometry(s), 0, false)] }
    }

    #[test]
    fn a_pane_is_finished_once_it_stood_and_while_there_is_room() {
        let window = 2282 * 1262;
        assert!(!may_finish(10, 10, window, MAX_FINISHED_PX), "just made: it may be moving");
        assert!(!may_finish(11, 10, window, MAX_FINISHED_PX));
        assert!(may_finish(10 + FINISH_AFTER_FRAMES, 10, window, MAX_FINISHED_PX));
        assert!(!may_finish(100, 10, window, window - 1), "no room left: drawn as it is made");
        assert!(may_finish(100, 10, 3840 * 2160, MAX_FINISHED_PX), "a window over a whole 4K screen can be finished");
    }

    #[test]
    fn a_change_away_from_the_glass_keeps_its_backdrop() {
        // A bar 40 px high over the top of the window, blurred 8 px: what is
        // drawn again reaches about 30 px into the window.
        let plan = Plan::new(RectF::new(100.0, 60.0, 200.0, 40.0), 8.0, 1.0);
        let mut w = Window { id: Id::new(), commit: CommitCounter::default(), damage: Rectangle::default() };
        let was = sig(plan, &w);
        w.commit.increment();
        // A line printed at the window's foot (element relative).
        w.damage = Rectangle::new((0, 280).into(), (400, 20).into());
        assert!(was.still(&sig(plan, &w), &[&w], Scale::from(1.0)), "far from the bar: nothing to make again");
        // A line at its top, under the bar's blur.
        w.damage = Rectangle::new((0, 0).into(), (400, 20).into());
        assert!(!was.still(&sig(plan, &w), &[&w], Scale::from(1.0)));
        // The glass moved.
        let moved = Plan::new(RectF::new(110.0, 60.0, 200.0, 40.0), 8.0, 1.0);
        assert!(!was.still(&sig(moved, &w), &[&w], Scale::from(1.0)));
    }
}
