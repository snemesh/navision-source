// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which way a monitor's picture is turned (#1629): the panel's own
//! orientation, as the kernel tells it (`panel orientation` of a
//! connector: tablets, handheld consoles, some convertibles have portrait
//! panels), and the `transform` of the monitor's entry in settings.json,
//! which wins over it, so a panel that tells it wrong can be put right.
//!
//! Names and directions are Wayland's (`wl_output.transform`, Smithay's
//! [`Transform`]): `90` turns the picture a quarter counter-clockwise,
//! the panel's "Left Side Up" (niri, KWin and Mutter read it so too).

use smithay::utils::Transform;

/// The names a setting may give, each with its turn; the first is the one
/// written back.
const NAMES: [(&str, Transform); 9] = [
    ("normal", Transform::Normal),
    ("90", Transform::_90),
    ("180", Transform::_180),
    ("270", Transform::_270),
    ("flipped", Transform::Flipped),
    ("flipped-90", Transform::Flipped90),
    ("flipped-180", Transform::Flipped180),
    ("flipped-270", Transform::Flipped270),
    ("0", Transform::Normal),
];

/// The turn a setting names: `normal` (or `0`), `90`, `180`, `270`,
/// `flipped`, `flipped-90`, `flipped-180`, `flipped-270`.
pub fn parse(name: &str) -> Result<Transform, String> {
    let name = name.trim();
    NAMES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, t)| t)
        .ok_or_else(|| format!("a transform is normal, 90, 180, 270, flipped, flipped-90, flipped-180 or flipped-270, not {name:?}"))
}

/// The name settings.json and `nova-ctl outputs` give `t`.
pub fn name(t: Transform) -> &'static str {
    NAMES.iter().find(|&&(_, n)| n == t).map_or("normal", |&(name, _)| name)
}

/// The turn of a panel whose `panel orientation` property is `kernel`
/// (the names of the kernel's `drm_panel_orientation`); none for one it
/// does not name ("Unknown" included).
pub fn of_panel(kernel: &str) -> Option<Transform> {
    match kernel {
        "Normal" => Some(Transform::Normal),
        "Upside Down" => Some(Transform::_180),
        "Left Side Up" => Some(Transform::_90),
        "Right Side Up" => Some(Transform::_270),
        _ => None,
    }
}

/// The turn a monitor runs with: its setting when it has a valid one,
/// else its panel's, else none. A setting that cannot be read is said in
/// the log and the panel's is kept.
pub fn chosen(setting: Option<&str>, panel: Option<Transform>, output: &str) -> Transform {
    match setting.map(parse) {
        Some(Ok(t)) => t,
        Some(Err(err)) => {
            tracing::warn!(%output, %err, "the monitor's transform in settings.json is not one: the panel's is kept");
            panel.unwrap_or(Transform::Normal)
        }
        None => panel.unwrap_or(Transform::Normal),
    }
}

/// The size of a picture of `(w, h)` pixels of the panel as the user sees
/// it, turned by `t`: a portrait panel turned a quarter is a landscape
/// screen. The same turn back gives the panel's size from the screen's.
pub fn upright<T: Copy>(t: Transform, (w, h): (T, T)) -> (T, T) {
    match t {
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => (h, w),
        _ => (w, h),
    }
}

/// The logical size of a monitor whose mode is `(w, h)` pixels at `scale`, turned by `t`.
pub fn logical_size(t: Transform, (w, h): (i32, i32), scale: f64) -> (f32, f32) {
    let (w, h) = upright(t, (w, h));
    ((w as f64 / scale) as f32, (h as f64 / scale) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_read_and_written_back() {
        for t in [Transform::Normal, Transform::_90, Transform::_180, Transform::_270, Transform::Flipped, Transform::Flipped90, Transform::Flipped180, Transform::Flipped270] {
            assert_eq!(parse(name(t)), Ok(t));
        }
        assert_eq!(parse("0"), Ok(Transform::Normal));
        assert_eq!(parse(" Flipped-90 "), Ok(Transform::Flipped90));
        assert!(parse("45").unwrap_err().contains("not \"45\""));
    }

    #[test]
    fn a_panel_is_turned_as_the_kernel_says() {
        assert_eq!(of_panel("Normal"), Some(Transform::Normal));
        assert_eq!(of_panel("Upside Down"), Some(Transform::_180));
        assert_eq!(of_panel("Left Side Up"), Some(Transform::_90));
        assert_eq!(of_panel("Right Side Up"), Some(Transform::_270), "the Steam Deck's 800 × 1280");
        assert_eq!(of_panel("Unknown"), None);
    }

    #[test]
    fn the_setting_wins_over_the_panel() {
        assert_eq!(chosen(None, None, "eDP-1"), Transform::Normal);
        assert_eq!(chosen(None, Some(Transform::_270), "eDP-1"), Transform::_270);
        assert_eq!(chosen(Some("normal"), Some(Transform::_270), "eDP-1"), Transform::Normal, "a panel that tells it wrong");
        assert_eq!(chosen(Some("sideways"), Some(Transform::_90), "eDP-1"), Transform::_90);
    }

    #[test]
    fn a_portrait_panel_turned_a_quarter_is_a_landscape_screen() {
        assert_eq!(logical_size(Transform::_270, (800, 1280), 1.0), (1280.0, 800.0));
        assert_eq!(logical_size(Transform::_180, (1920, 1080), 2.0), (960.0, 540.0));
        assert_eq!(upright(Transform::Flipped90, (3, 4)), (4, 3));
        assert_eq!(upright(Transform::Flipped, (3, 4)), (3, 4));
    }
}
