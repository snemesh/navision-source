// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's textures: a look baked whole, the drift of its satin
//! folds in strips, the still and the twinkling star dust, miniatures for
//! Settings, and the look before a change kept under the new one while
//! it dissolves in. Each style is baked by its own [`Bake`]: the satin
//! ([`satin`]), the glass hills ([`hills`]).

use super::*;
use nova_theme::WallStyle;
use smithay::backend::renderer::utils::DamageBag;

mod hills;
mod satin;

pub(super) use hills::WALLPAPER_HILLS;

/// How a wallpaper style is baked: a new style is a new baker, not a
/// branch in the painter.
trait Bake {
    /// Bake up to `rows` more rows of `look` into `next` (a style that
    /// does not drift bakes all of them at once).
    fn bake(&self, painter: &mut Painter, renderer: &mut GlesRenderer, look: &Look<'_>, next: &mut WallTexture, rows: i32) -> Result<(), GlesError>;
    /// The program of its miniatures: it takes `px_size`, `c0`–`c4`,
    /// `dark` and `radius`.
    fn preview<'a>(&self, programs: &'a WallPrograms) -> &'a GlesPixelProgram;
}

/// The baker of `style`.
fn baker(style: WallStyle) -> &'static dyn Bake {
    match style {
        WallStyle::Satin => &satin::Satin,
        WallStyle::Hills => &hills::Hills,
    }
}

/// The wallpaper's textures. What never drifts (the still stars) is baked
/// once per look into `still`. A drift step re-bakes the satin, one strip of
/// rows per frame, into a texture of its own that is shown once complete:
/// no frame pays for a whole bake, however much light the satin takes. The
/// satin's folds are baked at a resolution of their own (`satin`), at most
/// that of a 1080p screen, and the screen's rows filtered from them.
/// Textures are reused, so no step allocates or clears one.
///
/// A new look asked for at an opacity under 1 dissolves in: the texture
/// shown until then stays under it (`leaving`) until it is opaque, and
/// then becomes the spare one again.
pub(super) struct Wallpaper {
    /// Color fields in RGB, still-star coverage in A.
    still: Option<(Vec<f32>, GlesTexture)>,
    shown: Option<WallTexture>,
    /// The opacity `shown` was last drawn at.
    alpha: f32,
    /// What showed before a new look, under it while it dissolves in.
    leaving: Option<WallTexture>,
    /// The next drift step, partly baked.
    next: Option<WallTexture>,
    spare: Option<GlesTexture>,
    /// The folds of the bake under way, at their own resolution.
    satin: Option<GlesTexture>,
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self { still: None, shown: None, alpha: 1.0, leaving: None, next: None, spare: None, satin: None }
    }
}

/// A wallpaper texture and what it was baked for.
struct WallTexture {
    /// [`Look::steady_sig`]: everything but the drift phase.
    steady: Vec<f32>,
    time: f32,
    texture: GlesTexture,
    /// Rows baked so far, from the top.
    rows: i32,
    /// Rows of `satin` baked for it so far.
    satin: i32,
    /// New for every new look, so the damage tracker sees it. A drift step
    /// shown keeps the id of the texture it replaces and tells the change
    /// as damage ([`Self::damage`]): an element the tracker has not seen is
    /// redrawn whole, through every window and panel over it, while damage
    /// of one it knows stops at what is opaque over it — a step then
    /// redraws only the wallpaper that shows.
    id: Id,
    /// The drift steps shown with this id.
    damage: DamageBag<i32, Buffer>,
}

/// How many drift steps the wallpaper remembers the damage of: a frame
/// drawn into a buffer older than that redraws all of it, as smithay does
/// for a surface's damage (`MAX_DAMAGE_AGE`).
const STEPS_KEPT: usize = 4;

/// A drift step is baked in this many strips, one per frame. The folds step
/// every few ambient ticks (no fewer than this) and each tick asks for a frame (see
/// `NovaState::after_dispatch`), so a step is shown before the next one is
/// due.
const DRIFT_STRIPS: i32 = 3;

/// Rows of one drift strip of a wallpaper `height` rows high.
fn strip_rows(height: i32) -> i32 {
    (height + DRIFT_STRIPS - 1) / DRIFT_STRIPS
}

/// Everything a wallpaper bake depends on.
struct Look<'a> {
    /// Texture size, physical pixels.
    px: (i32, i32),
    /// Output scale the still stars are drawn at.
    scale: f32,
    style: WallStyle,
    /// Premultiplied colors.
    base: [f32; 4],
    colors: [[f32; 4]; 5],
    dark: bool,
    /// Drift phase of the folds.
    time: f32,
    /// The star dust, when it is on (logical coordinates).
    stars: Option<&'a [Star]>,
}

impl Look<'_> {
    fn star_alpha(&self) -> f32 {
        nova_paint::stars::still_alpha(self.dark)
    }

    /// What the still texture depends on.
    fn still_sig(&self) -> Vec<f32> {
        let head = [self.px.0 as f32, self.px.1 as f32, self.scale, self.stars.is_some() as u8 as f32, self.star_alpha()];
        head.into_iter().chain(self.base).chain(self.colors[..3].iter().flatten().copied()).collect()
    }

    /// What the wallpaper depends on, but for the drift phase.
    fn steady_sig(&self) -> Vec<f32> {
        let mut sig = self.still_sig();
        sig.extend(self.colors[3..].iter().flatten().copied());
        sig.push(self.dark as u8 as f32);
        sig.push(self.style as u8 as f32);
        sig
    }
}

impl Painter {
    /// Twinkling star dust: the few stars that twinkle are tiny elements of
    /// their own, so a twinkle repaints a few pixels; the rest are baked into
    /// the wallpaper texture.
    pub fn stars(&mut self, size: (f32, f32), dark: bool, time: f32, scale: f64) -> Vec<PixelShaderElement> {
        let s = scale as f32;
        let mut out = Vec::new();
        for st in self.field(size).iter().filter(|st| st.star.twinkles) {
            let a = st.star.twinkle(time, dark);
            let color = Color::WHITE.with_alpha(a).premultiplied();
            let r0 = st.star.r * s;
            out.push(self.cached(&st.id, |p| &p.star, to_area(st.star.rect()), &[a, s, r0], move || {
                vec![Uniform::new("px_scale", s), Uniform::new("r0", r0), u4("color", color)]
            }));
        }
        out
    }

    /// The wallpaper, baked into a screen-sized texture whenever it changes,
    /// at `alpha` over what showed before it: its elements, the topmost
    /// first. A new look is baked at once; a drift step (only `time`
    /// changed) shows a few frames later, when all its strips are baked.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what, where, and the output's scale and opacity
    pub fn wallpaper(&mut self, renderer: &mut GlesRenderer, size: (f32, f32), wall: &WallpaperLook, time: f32, dust: bool, scale: f64, alpha: f32) -> Vec<TextureElement> {
        let alpha = alpha.clamp(0.0, 1.0);
        let px = ((size.0 as f64 * scale).round() as i32, (size.1 as f64 * scale).round() as i32);
        let field = dust.then(|| self.field(size));
        let look = Look {
            px,
            scale: scale as f32,
            style: wall.style,
            base: wall.base.premultiplied(),
            colors: wall.colors.map(|c| c.premultiplied()),
            dark: wall.dark,
            // A still style never has a drift step to bake.
            time: if wall.style.drifts() { time } else { 0.0 },
            stars: field.as_deref(),
        };
        if let Err(err) = self.wallpaper_bake(renderer, &look, alpha) {
            tracing::warn!(?err, "wallpaper bake failed");
            self.wall = Wallpaper::default();
        }
        self.wall.alpha = alpha;
        if alpha >= 1.0 {
            if let Some(gone) = self.wall.leaving.take() {
                self.wall.spare.get_or_insert(gone.texture);
            }
        }
        let size = (size.0.round() as i32, size.1.round() as i32);
        let element = |w: &WallTexture, alpha: f32| {
            let px = w.texture.size();
            let src = Rectangle::<f64, Logical>::from_size((px.w as f64, px.h as f64).into());
            // Under 1 it lets what is under it show: nothing to skip there.
            let opaque = (alpha >= 1.0).then(|| vec![Rectangle::from_size((px.w, px.h).into())]);
            TextureRenderElement::from_texture_with_damage(w.id.clone(), renderer.context_id(), (0.0, 0.0), w.texture.clone(), 1, Transform::Normal, (alpha < 1.0).then_some(alpha), Some(src), Some(size.into()), opaque, w.damage.snapshot(), Kind::Unspecified)
        };
        let mut out: Vec<TextureElement> = self.wall.shown.iter().map(|w| element(w, alpha)).collect();
        out.extend(self.wall.leaving.iter().map(|w| element(w, 1.0)));
        out
    }

    /// A wallpaper in miniature over `rect`, its corners rounded to
    /// `radius`: baked once per look and size, then only copied, at `alpha`.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what, where, and the output's scale and opacity
    pub fn wallpaper_preview(&mut self, renderer: &mut GlesRenderer, id: &str, rect: RectF, radius: f32, wall: &WallpaperLook, scale: f64, alpha: f32) -> Option<TextureElement> {
        let area = to_area(rect);
        let s = scale as f32;
        let px = ((area.size.w as f32 * s).round().max(1.0) as i32, (area.size.h as f32 * s).round().max(1.0) as i32);
        let (base, colors) = (wall.base.premultiplied(), wall.colors.map(|c| c.premultiplied()));
        let dark = if wall.dark { 1.0f32 } else { 0.0 };
        let r = radius * s;
        let style = wall.style;
        let sig: [f32; 29] = super::sig([px.0 as f32, px.1 as f32, r, dark, style as u8 as f32].into_iter().chain(base).chain(colors.iter().flatten().copied()));
        let wall = self.wall_programs(renderer).inspect_err(|err| tracing::warn!(?err, "wallpaper programs")).ok()?;
        let (texture, ids) = self.baked(renderer, id, &sig, px, 1, false, |_, f| {
            let full = Rectangle::<f64, Buffer>::from_size((px.0 as f64, px.1 as f64).into());
            f.render_pixel_shader_to(
                baker(style).preview(&wall),
                full,
                Rectangle::<i32, Physical>::from_size(px.into()),
                full.size.to_i32_round(),
                None,
                1.0,
                &[
                    Uniform::new("px_scale", 1.0f32),
                    Uniform::new("px_size", (px.0 as f32, px.1 as f32)),
                    u4("c0", colors[0]),
                    u4("c1", colors[1]),
                    u4("c2", colors[2]),
                    u4("c3", colors[3]),
                    u4("c4", colors[4]),
                    Uniform::new("dark", dark),
                    Uniform::new("radius", r),
                ],
            )
        })?;
        let at = Point::<f64, Logical>::from((area.loc.x as f64, area.loc.y as f64)).to_physical(scale);
        Some(TextureRenderElement::from_static_texture(
            ids[0].clone(),
            renderer.context_id(),
            at,
            texture,
            1,
            Transform::Normal,
            (alpha < 1.0).then_some(alpha),
            Some(Rectangle::from_size((px.0 as f64, px.1 as f64).into())),
            Some(area.size),
            None,
            Kind::Unspecified,
        ))
    }

    /// Bring the wallpaper textures up to `look`: a new look (or size) is
    /// baked whole, now; a drift step gets one more strip of its own texture,
    /// which replaces the shown one when complete. A new look to be drawn
    /// at `alpha` under 1 keeps what showed under it.
    fn wallpaper_bake(&mut self, renderer: &mut GlesRenderer, look: &Look<'_>, alpha: f32) -> Result<(), GlesError> {
        let steady = look.steady_sig();
        if self.wall.shown.as_ref().is_none_or(|w| w.steady != steady) {
            if let Some(next) = self.wall.next.take() {
                self.wall.spare = Some(next.texture);
            }
            let shown = self.wall.shown.take();
            let leaving = self.wall.leaving.take();
            self.wall.leaving = match (alpha < 1.0, leaving, shown) {
                // A change on its way: what shows now, in one texture.
                (true, Some(under), Some(over)) if self.wall.alpha < 1.0 => Some(self.flatten(renderer, under, over, self.wall.alpha)?),
                (true, under, Some(over)) => {
                    self.wall.spare = under.map(|u| u.texture).or(self.wall.spare.take());
                    Some(over)
                }
                (true, under, None) => under,
                (false, under, over) => {
                    self.wall.spare = over.or(under).map(|w| w.texture).or(self.wall.spare.take());
                    None
                }
            };
            let mut next = self.wall_texture(renderer, look, steady)?;
            baker(look.style).bake(self, renderer, look, &mut next, look.px.1)?;
            self.wall.shown = Some(next);
            return Ok(());
        }
        if self.wall.next.is_none() && self.wall.shown.as_ref().is_some_and(|w| w.time != look.time) {
            self.wall.next = Some(self.wall_texture(renderer, look, steady)?);
        }
        // A step keeps the phase it started with: when the folds step again
        // before it is shown, the step after it takes the latest phase.
        let Some(mut next) = self.wall.next.take() else { return Ok(()) };
        baker(look.style).bake(self, renderer, look, &mut next, strip_rows(look.px.1))?;
        if next.rows >= look.px.1 {
            self.show(next);
        } else {
            self.wall.next = Some(next);
        }
        Ok(())
    }

    /// A texture to bake `look` into: the spare one when it has the size.
    fn wall_texture(&mut self, renderer: &mut GlesRenderer, look: &Look<'_>, steady: Vec<f32>) -> Result<WallTexture, GlesError> {
        let size: Size<i32, Buffer> = (look.px.0.max(1), look.px.1.max(1)).into();
        let texture = match self.wall.spare.take() {
            Some(t) if t.size() == size => t,
            _ => renderer.create_buffer(Fourcc::Abgr8888, size)?,
        };
        Ok(WallTexture { steady, time: look.time, texture, rows: 0, satin: 0, id: Id::new(), damage: DamageBag::new(STEPS_KEPT) })
    }

    /// `over` at `alpha` over `under`, drawn into `under`'s texture: the
    /// screen of a dissolve that a new change interrupts. `over`'s texture
    /// becomes the spare one.
    fn flatten(&mut self, renderer: &mut GlesRenderer, mut under: WallTexture, over: WallTexture, alpha: f32) -> Result<WallTexture, GlesError> {
        let px = under.texture.size();
        let full = Rectangle::<f64, Buffer>::from_size((px.w as f64, px.h as f64).into());
        let dest = Rectangle::<i32, Physical>::from_size((px.w, px.h).into());
        let mut target = renderer.bind(&mut under.texture)?;
        let mut frame = renderer.render(&mut target, dest.size, Transform::Normal)?;
        // Blended: no opaque region.
        frame.render_texture_from_to(&over.texture, full, dest, &[dest], &[], Transform::Normal, alpha, None, &[])?;
        let _ = frame.finish()?;
        drop(target);
        self.wall.spare = Some(over.texture);
        (under.id, under.damage) = (Id::new(), DamageBag::new(STEPS_KEPT));
        Ok(under)
    }

    /// A drift step baked whole: shown in place of the last one, as the
    /// same element with all of it changed ([`WallTexture::id`]).
    fn show(&mut self, mut next: WallTexture) {
        if let Some(old) = self.wall.shown.take() {
            let size = next.texture.size();
            (next.id, next.damage) = (old.id, old.damage);
            next.damage.add([Rectangle::from_size(size)]);
            self.wall.spare = Some(old.texture);
        }
        self.wall.shown = Some(next);
    }

    /// The still texture of `look`, baked first if `look` changed it.
    fn still(&mut self, renderer: &mut GlesRenderer, look: &Look<'_>) -> Result<GlesTexture, GlesError> {
        let still_sig = look.still_sig();
        if let Some((_, texture)) = self.wall.still.as_ref().filter(|(s, _)| *s == still_sig) {
            return Ok(texture.clone());
        }
        self.wall.still = None;
        let (px, s) = (look.px, look.scale);
        let full = Rectangle::<f64, Buffer>::from_size((px.0 as f64, px.1 as f64).into());
        let dest = Rectangle::<i32, Physical>::from_size(px.into());
        let wall = self.wall_programs(renderer)?;
        let texture = self.bake(renderer, px, |programs, f| {
            // Stars first, as black coverage: the color fields then add
            // their color with alpha 0 and leave the coverage in A.
            for st in look.stars.iter().flat_map(|f| f.iter()).map(|st| &st.star).filter(|st| !st.twinkles) {
                let [x, y, w, h] = st.still_px(s);
                let dest = Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
                let sz = Rectangle::<f64, Buffer>::from_size((dest.size.w as f64, dest.size.h as f64).into());
                f.render_pixel_shader_to(
                    &programs.star,
                    sz,
                    dest,
                    dest.size.to_logical(1).to_buffer(1, Transform::Normal),
                    None,
                    1.0,
                    &[Uniform::new("px_scale", 1.0f32), Uniform::new("r0", st.r * s), u4("color", [0.0, 0.0, 0.0, look.star_alpha()])],
                )?;
            }
            let cs = &look.colors;
            f.render_pixel_shader_to(
                &wall.still,
                full,
                dest,
                full.size.to_i32_round(),
                None,
                1.0,
                &[Uniform::new("px_scale", 1.0f32), u4("base", look.base), u4("c0", cs[0]), u4("c1", cs[1]), u4("c2", cs[2])],
            )
        })?;
        self.wall.still = Some((still_sig, texture.clone()));
        Ok(texture)
    }

    /// The star field of a screen size, laid out once per size: it is a few
    /// thousand hashed grid cells, too many to redo on every twinkle.
    fn field(&mut self, size: (f32, f32)) -> Rc<[Star]> {
        match &self.field {
            Some((s, stars)) if *s == size => stars.clone(),
            _ => {
                let stars: Rc<[Star]> = star_field(size).into();
                self.field = Some((size, stars.clone()));
                stars
            }
        }
    }

}

/// One star of the dust layer, with the cache id of its element.
pub(super) struct Star {
    /// "star-x-y", by grid cell.
    id: String,
    pub(super) star: nova_paint::stars::Star,
}

/// The stars of a screen of `size` ([`nova_paint::stars::field`]), each named.
fn star_field(size: (f32, f32)) -> Vec<Star> {
    nova_paint::stars::field(size).into_iter().map(|star| Star { id: format!("star-{}-{}", star.cell.0, star.cell.1), star }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cover_the_height_in_drift_strips_frames() {
        for height in [1, 2, 3, 4, 719, 720, 721, 1080, 1441, 2160] {
            let rows = strip_rows(height);
            assert!(rows * DRIFT_STRIPS >= height, "{height}");
            if height >= 100 {
                assert!(rows * (DRIFT_STRIPS - 1) < height, "{height}: a strip would go unused");
            }
        }
    }

    #[test]
    fn a_drift_step_changes_only_the_phase() {
        let look = |time: f32, dark: bool, c3: f32| Look {
            px: (3840, 2160),
            scale: 2.0,
            style: WallStyle::Satin,
            base: [0.9, 0.9, 1.0, 1.0],
            colors: [[0.5, 0.6, 0.9, 1.0], [0.8, 0.7, 0.9, 1.0], [0.9, 0.7, 0.6, 1.0], [0.6, 0.8, 0.9, c3], [0.9, 0.7, 0.9, 1.0]],
            dark,
            time,
            stars: None,
        };
        let a = look(1.0, false, 1.0);
        assert_eq!(a.steady_sig(), look(1.08, false, 1.0).steady_sig());
        assert_ne!(a.steady_sig(), look(1.0, true, 1.0).steady_sig());
        // The fourth and fifth colors are the satin's alone: the still texture stays.
        assert_ne!(a.steady_sig(), look(1.0, false, 0.5).steady_sig());
        assert_eq!(a.still_sig(), look(1.0, false, 0.5).still_sig());
        // Dark stars are brighter, and they live in the still texture.
        assert_ne!(a.still_sig(), look(1.0, true, 1.0).still_sig());
    }
}
