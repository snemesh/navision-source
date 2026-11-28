// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The indicator of a key that changed the system, for a client that
//! draws it itself: where the shell put it in a screen's scene, what it
//! says and when the last key came ([`HudNow`]), so the client brings it
//! in, runs its bar and fades it on its own clock. The compositor's own
//! indicator keeps moving as before: it is what says how long the client's
//! shows (the part's slot goes when it is gone), and it moves only in the
//! moments after a key.

use super::port::{HudNow, Shell};
use super::{serial, PartNow};
use nova_core::OutputId;
use nova_remote_protocol::scene::local::{hud::HudModel, Model};
use nova_shell_ui::Scene;

/// The indicator of `output`'s `scene`, while it shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.hud.clone()?;
    let (screen, zone) = shell.place(output);
    let zone = nova_anim::RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
    Some(PartNow { span, model: Model::Hud(model(shell.hud(output)?, zone)), pictures: Vec::new() })
}

/// The wire's indicator of `now`, laid out in `zone`.
fn model(now: HudNow, zone: nova_anim::RectF) -> HudModel {
    let look = now.look;
    HudModel {
        kind: now.kind,
        touched: serial(now.touched),
        icon: look.icon,
        label: look.label,
        detail: look.detail,
        value: look.value,
        level: look.level,
        faint: look.faint,
        top: now.top,
        zone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::hud::Look;
    use nova_paint::Icon;
    use std::time::{Duration, Instant};

    #[test]
    fn the_indicator_says_what_the_shell_does_and_when_its_last_key_came() {
        let t0 = Instant::now();
        let look = Look { icon: Icon::Sun, label: "Odyssey G8".into(), detail: String::new(), value: "80".into(), level: Some(0.8), faint: false };
        let zone = nova_anim::RectF::new(0.0, 0.0, 1280.0, 800.0);
        let first = model(HudNow { look: look.clone(), kind: "Brightness".into(), touched: t0, top: true }, zone);
        assert_eq!((first.icon, first.label.as_str(), first.value.as_str(), first.level, first.top), (Icon::Sun, "Odyssey G8", "80", Some(0.8), true));
        let again = model(HudNow { look, kind: "Brightness".into(), touched: t0 + Duration::from_millis(64), top: true }, zone);
        assert!(again.touched > first.touched, "another key at the same level is still news: it keeps the indicator");
        assert_ne!(again, first);
    }
}
