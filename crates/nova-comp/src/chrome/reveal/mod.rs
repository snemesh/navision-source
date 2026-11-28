// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The theme changing on screen: just before it changes, every output is
//! drawn as it is into a picture on the backend's renderer; then the new
//! theme is live under it and the old picture is drawn over it with a
//! growing circle cut out ([`circle`], the `reveal` shader of
//! `nova_render::Painter`), on the frame clock. The picture stays the same
//! element while only the shader's radius grows, so each step tells the
//! damage tracker the band it uncovered ([`circle::uncovered`]): without
//! it a monitor showed the circle only where something else was redrawn,
//! and the whole new theme at once as the picture went. The pictures go
//! once it is open.

mod circle;

use crate::render::{screen_picture, Chrome, NovaElement, Picture};
use crate::{frame::clock::Motion, state::NovaState};
use circle::Mask;
pub use circle::Origin;
use nova_core::{OutputId, Rect};
use nova_shell_ui::Action;
use smithay::{
    backend::renderer::{gles::GlesRenderer, utils::DamageBag},
    utils::{Buffer, Rectangle},
};
use std::time::Instant;

#[derive(Default)]
pub struct Reveal {
    opening: Option<circle::Reveal>,
    /// Each output as it was in the theme it is leaving.
    old: Vec<Old>,
    last: Option<Instant>,
    /// The last theme change, for a Remote Navision client that opens it
    /// over its own frame: its number, where it opens from, how long, and
    /// when it started.
    told: Option<(u64, Origin, f32, Instant)>,
}

/// An output in the theme it is leaving, and the bands of it the circle's
/// last steps uncovered, in the picture's pixels.
struct Old {
    output: OutputId,
    picture: Picture,
    uncovered: DamageBag<i32, Buffer>,
}

/// How many steps of the circle the damage of is kept: a frame drawn into a
/// buffer older than that redraws all of the picture (smithay keeps as many
/// for a surface, `MAX_DAMAGE_AGE`).
const STEPS_KEPT: usize = 4;

impl NovaState {
    /// The theme is about to change on screen: each output is drawn as it
    /// is now, and the new theme opens over it from `origin` (a theme
    /// picked by hand) or from the middle of the screen (one the clock
    /// changes).
    pub(crate) fn reveal_theme(&mut self, origin: Option<Origin>) {
        let Some(backend) = self.backend.clone() else { return };
        let secs = if origin.is_some() { circle::PICKED } else { circle::AUTO };
        let origin = origin.unwrap_or_else(|| self.screen_middle());
        let serial = self.reveal.told.map_or(1, |(n, ..)| n + 1);
        self.reveal.told = Some((serial, origin, secs, Instant::now()));
        let mut old = Vec::new();
        for output in self.wm.heads().iter().map(|h| h.id) {
            backend.offscreen(output, &mut |renderer, chrome, scale| match screen_picture(renderer, chrome, self, output, scale) {
                Ok(picture) => old.push(Old { output, picture, uncovered: DamageBag::new(STEPS_KEPT) }),
                Err(err) => tracing::warn!(%err, "no picture of the screen in its old theme"),
            });
        }
        if old.is_empty() {
            return;
        }
        self.reveal = Reveal { opening: Some(circle::Reveal::new(origin, secs, self.settings.motion())), old, last: None, told: self.reveal.told };
        self.frame.animate(Motion::Theme, true);
    }

    /// The theme change opening now, as a Remote Navision client opens it
    /// itself (`backend/remote/`): its number, origin and length, and how
    /// long (seconds of motion) ago it began, while it may still be opening.
    pub(crate) fn reveal_told(&self) -> Option<(u64, Origin, f32, f32)> {
        let (serial, origin, secs, at) = self.reveal.told?;
        let ago = nova_anim::clock::between(at, Instant::now());
        (ago < secs).then_some((serial, origin, secs, ago))
    }

    /// The middle of the screen the user works on, to open a theme from
    /// when nothing on screen picked it.
    pub(crate) fn screen_middle(&self) -> Origin {
        let s = self.wm.screen(self.wm.desktop().active_output());
        Origin { x: s.x + s.w / 2.0, y: s.y + s.h / 2.0, r0: 0.0 }
    }

    /// Where a theme picked with the pointer opens from: the middle of the
    /// theme choice under it, half its smaller side across. The choice is
    /// in the Settings app's window (the hits it tells, [`Self::ipc_app_hits`]),
    /// or in a panel of the shell's own.
    pub(crate) fn theme_click_origin(&self) -> Option<Origin> {
        let pos = self.input.pointer_pos();
        let (px, py) = (pos.x as f32, pos.y as f32);
        let inside = |x: f32, y: f32, w: f32, h: f32| px >= x && py >= y && px < x + w && py < y + h;
        let origin = |x: f32, y: f32, w: f32, h: f32| Origin { x: x + w / 2.0, y: y + h / 2.0, r0: w.min(h) / 2.0 };
        let in_app = self.ipc_app_hits().into_iter().rev().map(|h| (h.x as f32, h.y as f32, h.w as f32, h.h as f32, h.action)).find(|&(x, y, w, h, ref action)| is_theme_choice(action) && inside(x, y, w, h));
        if let Some((x, y, w, h, _)) = in_app {
            return Some(origin(x, y, w, h));
        }
        let output = self.wm.head_at(pos).map_or_else(|| self.wm.desktop().active_output(), |h| h.id);
        let screen = self.wm.screen(output);
        let hit = self.shell.scene(output)?.hits.iter().rev().find(|h| matches!(h.action, Action::Settings(nova_shell_ui::SettingsAction::Appearance(nova_shell_ui::settings::AppearanceAction::Theme(_)))) && inside(screen.x + h.rect.x, screen.y + h.rect.y, h.rect.w, h.rect.h))?;
        let r = hit.rect;
        Some(origin(screen.x + r.x, screen.y + r.y, r.w, r.h))
    }

    /// The renderer was made anew after a GPU reset: the old theme's
    /// pictures were drawn on the old one, so the new theme shows whole.
    pub(crate) fn reveal_let_go(&mut self) {
        if self.reveal.opening.is_some() {
            self.reveal = Reveal { told: self.reveal.told, ..Reveal::default() };
            self.frame.animate(Motion::Theme, false);
        }
    }

    /// After dispatch: the circle grows a frame per vblank while it opens;
    /// with nothing opening this costs a look at one field.
    pub fn reveal_tick(&mut self, now: Instant) {
        let r = &mut self.reveal;
        let Some(opening) = &mut r.opening else { return };
        let dt = nova_anim::clock::since(r.last, now);
        r.last = Some(now);
        let was = *opening;
        let moving = opening.step(dt);
        if !moving {
            *r = Reveal { told: r.told, ..Reveal::default() };
        } else {
            for old in &mut r.old {
                let s = self.wm.screen(old.output);
                let screen = (s.x, s.y, s.w, s.h);
                let band = circle::uncovered(was.mask(screen), opening.mask(screen), (s.w, s.h));
                old.uncovered.add(band.into_iter().map(|rect| texels(rect, old.picture.scale)));
            }
        }
        self.frame.animate(Motion::Theme, moving);
    }
}

/// `(x, y, w, h)` logical px of an output as whole pixels of its picture
/// drawn at `scale`, rounded outwards.
fn texels((x, y, w, h): (f32, f32, f32, f32), scale: f64) -> Rectangle<i32, Buffer> {
    let s = scale as f32;
    let (x0, y0) = ((x * s).floor() as i32, (y * s).floor() as i32);
    let (x1, y1) = (((x + w) * s).ceil() as i32, ((y + h) * s).ceil() as i32);
    Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
}

/// An app's hit (its action as `{:?}` writes it) is a theme choice in
/// Settings → Внешний вид.
fn is_theme_choice(action: &str) -> bool {
    action.starts_with("Settings(Appearance(Theme(")
}

/// The old theme over the scene of `output` (first = topmost), with the
/// circle the new one opens through cut out; nothing once it is open.
pub fn reveal_elements(renderer: &GlesRenderer, chrome: &Chrome, state: &NovaState, output: OutputId, scale: f64) -> Vec<NovaElement> {
    let r = &state.reveal;
    let (Some(opening), Some(old)) = (&r.opening, r.old.iter().find(|o| o.output == output)) else { return Vec::new() };
    let screen = state.wm.screen(output);
    let rect = Rect::new(0.0, 0.0, screen.w, screen.h);
    let element = match opening.mask((screen.x, screen.y, screen.w, screen.h)) {
        Mask::Fade(alpha) => old.picture.element(renderer, rect, alpha, scale),
        Mask::Circle { x, y, radius } => chrome.painter.reveal(old.picture.texture_with(renderer, rect, scale, old.uncovered.snapshot()), (x, y), radius, scale).into(),
    };
    vec![element]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shell_ui::settings::AppearanceAction;

    #[test]
    fn a_theme_choice_the_settings_app_tells_is_known_by_its_action() {
        let action: Action = AppearanceAction::Theme(1).into();
        assert!(is_theme_choice(&format!("{action:?}")), "{action:?}");
        let other: Action = AppearanceAction::Accent(1).into();
        assert!(!is_theme_choice(&format!("{other:?}")), "{other:?}");
    }

    #[test]
    fn a_band_covers_every_pixel_it_touches_at_the_pictures_scale() {
        assert_eq!(texels((10.2, 3.0, 5.0, 1.1), 1.5), Rectangle::new((15, 4).into(), (8, 3).into()));
        assert_eq!(texels((0.0, 0.0, 2560.0, 1440.0), 1.5), Rectangle::from_size((3840, 2160).into()));
    }
}
