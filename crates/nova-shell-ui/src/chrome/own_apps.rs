// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The faces of NovaOS's own apps that have no place of their own in the
//! dock ([`nova_apps::OwnApp`] says which): the glyph and colours their
//! running icon, the top bar's app dot and their «Программы» tile wear, so
//! they never fall back to a letter.

use nova_apps::OwnApp;
use nova_paint::Icon;
use nova_theme::{Color, Theme};

/// An own app's face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnFace {
    pub icon: Icon,
    /// The gradient of its disc, top to bottom.
    pub fill: [Color; 2],
    pub fg: Color,
}

/// The face of `app_id`, if it is one of NovaOS's own apps.
pub fn own_face(theme: &Theme, app_id: &str) -> Option<OwnFace> {
    nova_apps::own_app(app_id).map(|own| face(theme, own))
}

fn face(theme: &Theme, own: OwnApp) -> OwnFace {
    match own {
        // Pink, as Settings → Снимки экрана is.
        OwnApp::Markup => OwnFace { icon: Icon::Markup, fill: theme.accent.rose, fg: theme.accent.on_accent },
        // Teal, as the mockup's dock has it (`color.app.disks`).
        OwnApp::Disks => OwnFace { icon: Icon::Hdd, fill: theme.apps.disks.fill, fg: theme.apps.disks.fg },
        // The password window: the lock its dialog shows, in the accent.
        OwnApp::Polkit => OwnFace { icon: Icon::Lock, fill: theme.accent.chosen, fg: theme.accent.on_accent },
        // «Просмотр»: a picture on the sky blue of macOS's Preview.
        OwnApp::View => OwnFace { icon: Icon::Image, fill: theme.accent.sky, fg: theme.accent.on_accent },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_wears_its_own_glyph_and_others_do_not() {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        assert_eq!(own_face(&theme, "nova-shot").map(|a| a.icon), Some(Icon::Markup));
        assert_eq!(own_face(&theme, "nova-disks").map(|a| a.icon), Some(Icon::Hdd));
        assert_eq!(own_face(&theme, "nova-view").map(|a| a.icon), Some(Icon::Image), "«Просмотр», not a letter (#2135)");
        assert!(own_face(&theme, "org.telegram.desktop").is_none());
        assert!(OwnApp::ALL.iter().all(|a| own_face(&theme, a.app_id()).is_some()), "every own app has a face");
    }
}
