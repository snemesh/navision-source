// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture for the phone is opaque: what is transparent in it is laid on what a person sees under it on the
//! screen, in the user's light or dark. A window's own drawing is glass the compositor fills in on the screen; alone
//! it is text on nothing, and the phone shows a picture on black. Straight (not premultiplied) alpha, in sRGB.
use nova_theme::{Choice, Color, Mode, Palette, Theme};

/// What lies under a picture's transparent pixels on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Under {
    /// The desktop: a window shown with its frame, glass and shadow, whose margins and corners are the desktop's.
    Desktop,
    /// The window's glass: what its app draws, without the frame and glass the compositor puts under it.
    Window,
}

/// Pixels a picture may have: the longer side is at most `capture::EDGE`.
const MAX_PIXELS: u64 = super::capture::EDGE as u64 * super::capture::EDGE as u64;

/// The design tokens this build ships with: the same release's as the compositor's.
fn theme() -> Option<Theme> { Theme::from_json(include_str!("../../../../../design/tokens.json")).ok() }

/// Light or dark now, as the user chose in Settings and the clock says.
pub(crate) fn mode_now() -> Mode {
    Choice::read(&nova_paths::xdg::settings()).mode(nova_time::local_now().hour() as u32)
}

/// `top` laid over the opaque `under`, straight alpha.
fn over(top: Color, under: Color) -> Color {
    let mix = |t: f32, u: f32| t * top.a + u * (1.0 - top.a);
    Color::rgba(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b), 1.0)
}

/// The opaque colour under a picture: the desktop's base, and for a window its glass over it.
pub(crate) fn backdrop(palette: &Palette, under: Under) -> [u8; 3] {
    let base = palette.wallpaper_base.with_alpha(1.0);
    let c = match under { Under::Desktop => base, Under::Window => over(palette.window, base) };
    let [r, g, b, _] = c.to_rgba8();
    [r, g, b]
}

/// Lays straight RGBA `rgba` on the opaque `bg` in place; whether any pixel was not opaque.
fn flatten(rgba: &mut [u8], bg: [u8; 3]) -> bool {
    let mut changed = false;
    for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
        let a = px[3] as u32;
        if a == 255 { continue; }
        for i in 0..3 { px[i] = ((px[i] as u32 * a + bg[i] as u32 * (255 - a) + 127) / 255) as u8; }
        px[3] = 255;
        changed = true;
    }
    changed
}

/// `png` with no transparency left, laid on what is `under` it in `mode`; the same bytes when it is opaque already.
pub(crate) fn opaque(png: Vec<u8>, under: Under, mode: Mode) -> Result<Vec<u8>, String> {
    let (w, h, mut rgba) = nova_image::decode(&png, MAX_PIXELS)?;
    let theme = theme().ok_or("the built-in design tokens do not parse")?;
    if !flatten(&mut rgba, backdrop(theme.palette(mode), under)) { return Ok(png); }
    nova_image::encode_png(w, h, &rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_is_laid_on_the_backdrop_with_straight_alpha() {
        let mut px = [0, 0, 0, 0, 255, 0, 0, 128, 10, 20, 30, 255];
        assert!(flatten(&mut px, [200, 100, 50]));
        assert_eq!(px, [200, 100, 50, 255, 228, 50, 25, 255, 10, 20, 30, 255], "clear, half red, opaque");
        let mut solid = [1, 2, 3, 255];
        assert!(!flatten(&mut solid, [9, 9, 9]));
    }

    #[test]
    fn a_window_lies_on_its_glass_light_or_dark() {
        let theme = theme().expect("tokens");
        let light = backdrop(theme.palette(Mode::Light), Under::Window);
        let dark = backdrop(theme.palette(Mode::Dark), Under::Window);
        assert!(light.iter().all(|&c| c > 200), "light glass is light: {light:?}");
        assert!(dark.iter().all(|&c| c < 80), "dark glass is dark: {dark:?}");
        assert_ne!(backdrop(theme.palette(Mode::Light), Under::Desktop), light);
    }

    #[test]
    fn a_transparent_picture_comes_out_opaque_and_an_opaque_one_unchanged() {
        // Dark text of the light theme on nothing: on the phone's black it would not be seen.
        let rgba: Vec<u8> = (0..64).flat_map(|i| if i % 3 == 0 { [27, 29, 46, 255] } else { [0, 0, 0, 0] }).collect();
        let png = nova_image::encode_png(8, 8, &rgba).unwrap();
        let out = opaque(png, Under::Window, Mode::Light).unwrap();
        let (w, h, px) = nova_image::decode(&out, MAX_PIXELS).unwrap();
        assert_eq!((w, h), (8, 8));
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "every pixel opaque");
        assert!(px.as_chunks::<4>().0.iter().filter(|p| p[0] > 200).count() > 32, "what was clear is the light glass");
        let solid = nova_image::encode_png(2, 2, &[5; 16].map(|_| 255)).unwrap();
        assert_eq!(opaque(solid.clone(), Under::Desktop, Mode::Dark).unwrap(), solid);
        assert!(opaque(b"not a picture".to_vec(), Under::Window, Mode::Light).is_err());
    }
}
