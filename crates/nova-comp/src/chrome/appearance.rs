// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's look in the running compositor: the accent and the glass
//! sliders of Settings → Внешний вид, kept in the settings and applied to
//! the theme everything is drawn with. A new accent eases in on the frame
//! clock; a slider follows the pointer while its button is held and is
//! saved when it is let go.

use crate::{
    frame::clock::Motion,
    pointer::grabs::{passthrough, BTN_LEFT},
    state::NovaState,
};
use crate::frame::clock::Redraw;
use nova_anim::RectF;
use nova_paint::slider;
use nova_shell_ui::SliderKey;
use nova_theme::GlassPrefs;
use smithay::{
    input::pointer::{
        AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Serial},
};

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// a new accent eases in on the client's clock, told once by the look ([`nova_theme::Recolor`]).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "recolor" };

/// The glass sliders at `value` (0 to 1) of `key`'s range, `blur_max` px
/// the most blur; rounded to whole steps as the kit shows them.
fn slid(glass: GlassPrefs, key: SliderKey, value: f32, blur_max: f32) -> GlassPrefs {
    let value = value.clamp(0.0, 1.0);
    match key {
        SliderKey::Transparency => GlassPrefs { transparency: Some((value * 100.0).round()), ..glass },
        SliderKey::Blur => GlassPrefs { blur: Some((value * blur_max).round()), ..glass },
        // The control centre's and the voice's: not the glass.
        SliderKey::Volume | SliderKey::Brightness | SliderKey::MusicPosition | SliderKey::MusicVolume | SliderKey::SpeechSpeed | SliderKey::PointerSpeed | SliderKey::ScrollSpeed | SliderKey::DockMagnify
        | SliderKey::SoundsVolume
        | SliderKey::ChatTextSize
        | SliderKey::Stream(_)
        | SliderKey::Key(_) => glass,
    }
}

impl NovaState {
    /// Draw with the theme in the settings' look from the next frame on;
    /// a new accent eases in ([`nova_theme::Recolor`]).
    pub fn apply_look(&mut self) {
        *self.shell.theme_mut() = self.shell.base().styled(self.settings.look());
        let accent = self.shell.theme().accent.chosen;
        self.shell.recolor_mut().to(accent, std::time::Instant::now(), self.settings.motion());
        self.shell.theme_mut().accent.chosen = self.shell.recolor().now();
        self.frame.redraw(Redraw::Look);
        self.refresh_app_look();
    }

    /// After dispatch: a new accent moves to `now`, with a frame per
    /// vblank while it does.
    pub fn recolor_tick(&mut self, now: std::time::Instant) {
        let moving = self.shell.recolor_mut().tick(now);
        self.shell.theme_mut().accent.chosen = self.shell.recolor().now();
        self.frame.animate(Motion::Accent, moving);
    }

    /// The accent by its index in the tokens; the apps follow the file.
    pub fn set_accent(&mut self, i: usize) {
        let Some(id) = self.shell.base().accents.get(i).map(|a| a.id.clone()) else { return };
        if self.settings.look().accent == id {
            return;
        }
        tracing::info!(accent = %id, "accent changed");
        self.settings.look_mut().accent = id;
        self.settings.save();
        self.apply_look();
    }

    /// The glass sliders set from outside (`nova-ctl glass`): what is
    /// given changes, held to the sliders' ranges and steps, and is saved.
    pub fn set_glass(&mut self, transparency: Option<f32>, blur: Option<f32>) {
        let max = self.shell.base().glass.blur_max.max(1.0);
        let mut glass = self.settings.look().glass;
        if let Some(t) = transparency {
            glass = slid(glass, SliderKey::Transparency, t / 100.0, max);
        }
        if let Some(b) = blur {
            glass = slid(glass, SliderKey::Blur, b / max, max);
        }
        if glass != self.settings.look().glass {
            self.settings.look_mut().glass = glass;
            self.settings.save();
            self.apply_look();
            tracing::info!(?glass, "glass changed");
        }
    }

    /// A glass slider moved to `value` of its range: drawn at once, saved
    /// when the pointer lets go.
    fn slide_to(&mut self, key: SliderKey, value: f32) {
        if matches!(key, SliderKey::Volume | SliderKey::Brightness | SliderKey::Stream(_)) {
            return self.control_slide(key, value);
        }
        if matches!(key, SliderKey::MusicPosition | SliderKey::MusicVolume) {
            return self.music_slide(key, value);
        }
        if key == SliderKey::SpeechSpeed {
            return self.speech_slide(value);
        }
        if matches!(key, SliderKey::PointerSpeed | SliderKey::ScrollSpeed) {
            return self.pointer_slide(key, value);
        }
        if key == SliderKey::DockMagnify {
            return self.set_magnify(None, Some(value));
        }
        if let SliderKey::Key(k) = key {
            return self.key_slide(k, value);
        }
        if key == SliderKey::SoundsVolume {
            self.settings.sounds_mut().volume = value;
            return self.frame.redraw(Redraw::Settings);
        }
        if key == SliderKey::ChatTextSize {
            crate::settings_page::assistant_look::slide(self, value);
            return self.frame.redraw(Redraw::Settings);
        }
        let glass = slid(self.settings.look().glass, key, value, self.shell.base().glass.blur_max);
        if glass != self.settings.look().glass {
            self.settings.look_mut().glass = glass;
            self.apply_look();
        }
    }

    /// A slider let go at its value: what it changed is kept.
    fn slide_end(&mut self, key: SliderKey) {
        // The control centre's sliders change the system, not settings.json —
        // but for NovaOS's own brightness (a monitor without DDC/CI).
        if key == SliderKey::Brightness && self.soft_brightness_in_use() {
            self.settings.save();
        }
        if matches!(key, SliderKey::SpeechSpeed | SliderKey::PointerSpeed | SliderKey::ScrollSpeed | SliderKey::DockMagnify) {
            self.settings.save();
        }
        // The volume let go is heard at once, as macOS taps it.
        if key == SliderKey::SoundsVolume {
            self.settings.save();
            self.ui_sound(nova_sound::Sound::Press, 0);
        }
        if key == SliderKey::ChatTextSize {
            crate::settings_page::assistant_look::slide_end(self);
        }
        if let SliderKey::Key(_) = key {
            self.key_slide_end();
        }
        self.music_slide_end(key);
        if matches!(key, SliderKey::Transparency | SliderKey::Blur) {
            self.settings.save();
            tracing::info!(glass = ?self.settings.look().glass, "glass changed");
        }
    }

    /// A slider the Settings app's pointer holds at `value` of its range:
    /// drawn at once, its value shown in a tip, kept when let go.
    pub(crate) fn slider_hold(&mut self, key: SliderKey, value: f32) {
        *self.shell.sliding_mut() = Some(key);
        self.slide_to(key, value.clamp(0.0, 1.0));
        self.frame.redraw(Redraw::Look);
    }

    /// The Settings app let its slider go.
    pub(crate) fn slider_let(&mut self, key: SliderKey) {
        *self.shell.sliding_mut() = None;
        self.slide_end(key);
        self.frame.redraw(Redraw::Look);
    }

    /// A press on a slider whose track lies at `track` on the output under
    /// the pointer: the value jumps there and follows the pointer until the
    /// button is let go. Returns `true` when the grab started.
    pub fn begin_slide(&mut self, key: SliderKey, track: RectF, start: GrabStartData<NovaState>, serial: Serial) -> bool {
        let Some(pointer) = self.seat.get_pointer() else { return false };
        let pos = self.input.pointer_pos();
        let Some(head) = self.wm.head_at(pos) else { return false };
        // The scene is laid out in the output's coordinates, the pointer moves in global ones.
        let s = self.wm.screen(head.id);
        let track = RectF::new(track.x + s.x, track.y + s.y, track.w, track.h);
        *self.shell.sliding_mut() = Some(key);
        self.slide_to(key, slider::value_at(pos.x as f32, track));
        pointer.set_grab(self, SliderGrab { start, key, track }, serial, Focus::Clear);
        true
    }
}

/// A slider held by the pointer: motion moves its value.
struct SliderGrab {
    start: GrabStartData<NovaState>,
    key: SliderKey,
    /// The track in global coordinates.
    track: RectF,
}

impl PointerGrab<NovaState> for SliderGrab {
    fn motion(&mut self, data: &mut NovaState, handle: &mut PointerInnerHandle<'_, NovaState>, _focus: Option<(WlSurface, Point<f64, Logical>)>, event: &MotionEvent) {
        handle.motion(data, None, event);
        data.slide_to(self.key, slider::value_at(event.location.x as f32, self.track));
    }
    fn unset(&mut self, data: &mut NovaState) {
        *data.shell.sliding_mut() = None;
        data.frame.redraw(Redraw::Look);
        data.slide_end(self.key);
    }
    passthrough!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_round_to_whole_steps_and_keep_the_other() {
        let g = slid(GlassPrefs::default(), SliderKey::Transparency, 0.456, 60.0);
        assert_eq!(g, GlassPrefs { transparency: Some(46.0), blur: None, blur_in_vm: None });
        let g = slid(g, SliderKey::Blur, 0.5, 60.0);
        assert_eq!(g, GlassPrefs { transparency: Some(46.0), blur: Some(30.0), blur_in_vm: None });
        assert_eq!(slid(g, SliderKey::Blur, 1.7, 60.0).blur, Some(60.0), "held at the end");
    }

    #[test]
    fn the_accent_eases_in_on_the_client_by_recolor() {
        // T30: a client that asks for `Draws::recolor` eases a new accent
        // in itself, with `nova_theme::Recolor`, told once by the look.
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "recolor" });
    }
}
