// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the pointer and scrolling feel (Settings → Мышь и трекпад): the
//! user's choices ([`PointerPrefs`], kept in the settings), the devices
//! they are given to ([`PointerDevice`]: libinput's, as the udev backend
//! hands them in) and the scrolling speed, which the compositor applies
//! itself so it works in every backend.

use serde::{Deserialize, Serialize};

/// What the user chose for every mouse and trackpad.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointerPrefs {
    /// libinput's speed, -1 (slowest) to 1; 0 is its default.
    pub speed: f32,
    /// Scrolling goes this many times as far as the device says.
    pub scroll: f32,
    /// libinput's adaptive profile; off: flat.
    pub acceleration: bool,
    pub tap_to_click: bool,
    /// Clickfinger: two fingers click right, three the middle; off: the
    /// pad's bottom areas do.
    pub two_finger_click: bool,
    /// Disable-while-typing.
    pub typing_rests_trackpad: bool,
}

/// libinput's defaults for most trackpads, and scrolling as the device scrolls.
impl Default for PointerPrefs {
    fn default() -> Self {
        PointerPrefs { speed: 0.0, scroll: 1.0, acceleration: true, tap_to_click: false, two_finger_click: true, typing_rests_trackpad: true }
    }
}

/// The scrolling slider spans a quarter to four times the device's own
/// distance; its middle is the device's.
const SCROLL_RANGE: f32 = 4.0;

impl PointerPrefs {
    /// The pointer's speed as the slider shows it, 0 to 1.
    pub fn speed_slider(&self) -> f32 {
        ((self.speed + 1.0) / 2.0).clamp(0.0, 1.0)
    }

    pub fn set_speed_slider(&mut self, value: f32) {
        // Steps of a twentieth, so a saved value reads back the same.
        self.speed = ((value.clamp(0.0, 1.0) * 2.0 - 1.0) * 20.0).round() / 20.0;
    }

    /// The scrolling's speed as the slider shows it, 0 to 1.
    pub fn scroll_slider(&self) -> f32 {
        ((self.scroll.max(f32::EPSILON).log(SCROLL_RANGE) + 1.0) / 2.0).clamp(0.0, 1.0)
    }

    pub fn set_scroll_slider(&mut self, value: f32) {
        let factor = SCROLL_RANGE.powf(value.clamp(0.0, 1.0) * 2.0 - 1.0);
        self.scroll = (factor * 100.0).round() / 100.0;
    }
}

/// A mouse or trackpad that takes the user's choices; what it does not
/// have (a mouse has no tapping) it leaves alone.
pub trait PointerDevice {
    fn configure(&mut self, prefs: &PointerPrefs);
    /// The same device as `other` (a removal names the one it removes).
    fn same(&self, other: &dyn PointerDevice) -> bool;
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The mice and trackpads connected now, each given the choices when it
/// comes and again when they change.
#[derive(Default)]
pub struct PointerDevices(Vec<Box<dyn PointerDevice>>);

impl PointerDevices {
    pub fn added(&mut self, mut device: Box<dyn PointerDevice>, prefs: &PointerPrefs) {
        device.configure(prefs);
        self.0.push(device);
    }

    pub fn removed(&mut self, device: &dyn PointerDevice) {
        self.0.retain(|d| !d.same(device));
    }

    pub fn apply(&mut self, prefs: &PointerPrefs) {
        self.0.iter_mut().for_each(|d| d.configure(prefs));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.len()
    }
}

/// libinput's device: every choice it has a setting for.
impl PointerDevice for smithay::reexports::input::Device {
    fn configure(&mut self, p: &PointerPrefs) {
        use smithay::reexports::input::{AccelProfile, ClickMethod};
        if self.config_accel_is_available() {
            let _ = self.config_accel_set_speed(p.speed.clamp(-1.0, 1.0) as f64);
            let profile = if p.acceleration { AccelProfile::Adaptive } else { AccelProfile::Flat };
            if self.config_accel_profiles().contains(&profile) {
                let _ = self.config_accel_set_profile(profile);
            }
        }
        if self.config_tap_finger_count() > 0 {
            let _ = self.config_tap_set_enabled(p.tap_to_click);
        }
        let method = if p.two_finger_click { ClickMethod::Clickfinger } else { ClickMethod::ButtonAreas };
        if self.config_click_methods().contains(&method) {
            let _ = self.config_click_set_method(method);
        }
        if self.config_dwt_is_available() {
            let _ = self.config_dwt_set_enabled(p.typing_rests_trackpad);
        }
    }

    fn same(&self, other: &dyn PointerDevice) -> bool {
        other.as_any().downcast_ref::<Self>().is_some_and(|o| o == self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl crate::state::NovaState {
    /// The choices changed: every connected device takes them now.
    pub(crate) fn apply_pointer_prefs(&mut self) {
        let prefs = self.settings.pointer();
        self.input.pointer_devices.apply(&prefs);
    }

    /// A speed slider held at `value`: the devices take it at once, so the
    /// hand feels it while it moves; saved when let go.
    pub(crate) fn pointer_slide(&mut self, key: nova_shell_ui::SliderKey, value: f32) {
        let p = self.settings.pointer_mut();
        match key {
            nova_shell_ui::SliderKey::PointerSpeed => p.set_speed_slider(value),
            _ => p.set_scroll_slider(value),
        }
        self.apply_pointer_prefs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    struct Fake(u32, Rc<RefCell<Vec<(u32, PointerPrefs)>>>);

    impl PointerDevice for Fake {
        fn configure(&mut self, prefs: &PointerPrefs) {
            self.1.borrow_mut().push((self.0, *prefs));
        }
        fn same(&self, other: &dyn PointerDevice) -> bool {
            other.as_any().downcast_ref::<Self>().is_some_and(|o| o.0 == self.0)
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    #[test]
    fn a_device_takes_the_choices_when_it_comes_and_when_they_change() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut devices = PointerDevices::default();
        let mut prefs = PointerPrefs::default();
        devices.added(Box::new(Fake(1, log.clone())), &prefs);
        devices.added(Box::new(Fake(2, log.clone())), &prefs);
        assert_eq!(log.borrow().len(), 2, "each configured as it comes");
        devices.removed(&Fake(1, log.clone()));
        assert_eq!(devices.len(), 1);
        prefs.tap_to_click = true;
        devices.apply(&prefs);
        assert_eq!(log.borrow().last(), Some(&(2, prefs)), "only the one still connected");
        assert_eq!(log.borrow().len(), 3);
    }

    #[test]
    fn the_sliders_cover_libinputs_range_and_read_back_what_they_set() {
        let mut p = PointerPrefs::default();
        assert_eq!((p.speed_slider(), p.scroll_slider()), (0.5, 0.5), "the middle is the default");
        p.set_speed_slider(1.0);
        assert_eq!(p.speed, 1.0);
        p.set_speed_slider(0.0);
        assert_eq!(p.speed, -1.0);
        p.set_speed_slider(0.73);
        assert!((p.speed_slider() - 0.73).abs() < 0.03);
        p.set_scroll_slider(0.0);
        assert_eq!(p.scroll, 0.25);
        p.set_scroll_slider(1.0);
        assert_eq!(p.scroll, 4.0);
        p.set_scroll_slider(0.5);
        assert_eq!(p.scroll, 1.0);
        p.set_scroll_slider(0.8);
        assert!((p.scroll_slider() - 0.8).abs() < 0.01);
    }

    #[test]
    fn an_older_settings_file_keeps_libinputs_defaults() {
        let p: PointerPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, PointerPrefs::default());
    }
}
