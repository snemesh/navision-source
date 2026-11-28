// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform},
};

/// Draws the wrapped element through a texture shader of its own: one
/// that rounds corners off it, or one that only changes its colours.
pub struct Clipped<E> {
    inner: E,
    program: GlesTexProgram,
    uniforms: Vec<Uniform<'static>>,
    cut: Cut,
    /// What the shader does changes from frame to frame (a cut growing):
    /// the whole element is damage every frame.
    restless: bool,
}

/// What the shader leaves of the element, for the damage tracker.
#[derive(Debug, Clone, Copy)]
enum Cut {
    /// The two bottom corners, squares of this side in physical px.
    Bottom(i32),
    /// Everything outside this rect (element relative, physical px) and
    /// its four corners, squares of side `corner`.
    Inside { rect: Rectangle<i32, Physical>, corner: i32 },
    /// A shape that moves: nothing of it is claimed opaque.
    Clear,
}

impl<E> Clipped<E> {
    /// Rounded off at its two bottom corners, `corner` px wide.
    pub fn new(inner: E, program: GlesTexProgram, uniforms: Vec<Uniform<'static>>, corner: i32) -> Self {
        Self { inner, program, uniforms, cut: Cut::Bottom(corner), restless: false }
    }

    /// Only what is inside `rect` (element relative), its corners rounded
    /// `corner` px wide.
    pub fn inside(inner: E, program: GlesTexProgram, uniforms: Vec<Uniform<'static>>, rect: Rectangle<i32, Physical>, corner: i32) -> Self {
        Self { inner, program, uniforms, cut: Cut::Inside { rect, corner }, restless: false }
    }

    /// Cut to a shape that changes from frame to frame: it never claims to
    /// hide what is under it.
    pub fn clear(inner: E, program: GlesTexProgram, uniforms: Vec<Uniform<'static>>) -> Self {
        Self { inner, program, uniforms, cut: Cut::Clear, restless: false }
    }

    /// The cut or the opacity changes from frame to frame while the
    /// client's buffer stays: all of it is redrawn each frame, which the
    /// damage tracker would not know from the buffer alone.
    pub fn restless(mut self) -> Self {
        self.restless = true;
        self
    }
}

impl<E: Element> Element for Clipped<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        if self.restless {
            return DamageSet::from_slice(&[Rectangle::from_size(self.inner.geometry(scale).size)]);
        }
        self.inner.damage_since(scale, commit)
    }
    /// What the client marked opaque, minus the rounded corners: the damage
    /// tracker then skips the wallpaper and windows hidden under it.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let regions = self.inner.opaque_regions(scale);
        if regions.is_empty() {
            return regions;
        }
        match self.cut {
            Cut::Bottom(corner) => corner_cut(regions.iter().copied(), self.inner.geometry(scale).size, corner).into_iter().collect(),
            Cut::Inside { rect, corner } => inside_cut(regions.iter().copied(), rect, corner).into_iter().collect(),
            Cut::Clear => OpaqueRegions::default(),
        }
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

/// `regions` (element relative) without the two bottom corner squares of
/// side `corner` of an element of `size`.
fn corner_cut(regions: impl IntoIterator<Item = Rectangle<i32, Physical>>, size: Size<i32, Physical>, corner: i32) -> Vec<Rectangle<i32, Physical>> {
    let r = corner.clamp(0, (size.w / 2).min(size.h));
    let corners = [
        Rectangle::new((0, size.h - r).into(), (r, r).into()),
        Rectangle::new((size.w - r, size.h - r).into(), (r, r).into()),
    ];
    Rectangle::subtract_rects_many(regions, corners)
}

/// `regions` (element relative) inside `rect`, without its four corner
/// squares of side `corner`.
fn inside_cut(regions: impl IntoIterator<Item = Rectangle<i32, Physical>>, rect: Rectangle<i32, Physical>, corner: i32) -> Vec<Rectangle<i32, Physical>> {
    let r = corner.clamp(0, (rect.size.w / 2).min(rect.size.h / 2));
    let (x0, y0, x1, y1) = (rect.loc.x, rect.loc.y, rect.loc.x + rect.size.w - r, rect.loc.y + rect.size.h - r);
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| Rectangle::new((x, y).into(), (r, r).into()));
    let within: Vec<_> = regions.into_iter().filter_map(|g| g.intersection(rect)).collect();
    Rectangle::subtract_rects_many(within, corners)
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Clipped<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        frame.override_default_tex_program(self.program.clone(), self.uniforms.clone());
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions);
        frame.clear_tex_program_override();
        result
    }

    /// Direct scanout would bypass the clipping shader.
    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{corner_cut, inside_cut};
    use smithay::utils::{Physical, Rectangle};

    fn area(rects: &[Rectangle<i32, Physical>]) -> i32 {
        rects.iter().map(|r| r.size.w * r.size.h).sum()
    }

    #[test]
    fn rounded_bottom_corners_are_not_opaque() {
        let full = Rectangle::<i32, Physical>::from_size((200, 100).into());
        let cut = corner_cut([full], full.size, 20);
        assert_eq!(area(&cut), 200 * 100 - 2 * 20 * 20);
        for corner in [(0, 99), (199, 99), (19, 80)] {
            assert!(!cut.iter().any(|r| r.contains(corner)), "{corner:?} must stay see-through");
        }
        assert!(cut.iter().any(|r| r.contains((0, 0))) && cut.iter().any(|r| r.contains((100, 99))));
    }

    #[test]
    fn only_the_inside_of_a_rect_stays_opaque_without_its_corners() {
        let full = Rectangle::<i32, Physical>::from_size((240, 140).into());
        let rect = Rectangle::<i32, Physical>::new((20, 20).into(), (200, 100).into());
        let cut = inside_cut([full], rect, 10);
        assert_eq!(area(&cut), 200 * 100 - 4 * 10 * 10);
        for outside in [(0, 0), (19, 60), (230, 60), (120, 125)] {
            assert!(!cut.iter().any(|r| r.contains(outside)), "{outside:?} is the client's shadow, cut away");
        }
        for corner in [(20, 20), (219, 20), (20, 119), (219, 119)] {
            assert!(!cut.iter().any(|r| r.contains(corner)), "{corner:?} is rounded off");
        }
        assert!(cut.iter().any(|r| r.contains((120, 70))));
    }

    #[test]
    fn regions_away_from_the_corners_are_kept() {
        let size = (200, 100).into();
        let top = Rectangle::<i32, Physical>::new((10, 0).into(), (50, 30).into());
        assert_eq!(corner_cut([top], size, 20), vec![top]);
    }
}
