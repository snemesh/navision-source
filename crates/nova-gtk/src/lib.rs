// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GTK's look from NovaOS's design tokens, as text: the stylesheets of a
//! GTK 3 and a GTK 4 theme ([`theme_css`]) and libadwaita's colours
//! ([`libadwaita_css`]). Pure: it writes no files and runs no GTK; the
//! compositor puts the text where GTK reads it (`nova-comp/src/programs/look`).
//!
//! A theme is GTK's own Adwaita with NovaOS's rules over it ([`rules`]), so
//! everything NovaOS does not restyle still looks right. Every look has a
//! name of its own ([`theme_name`]): a running GTK 3 app loads a theme again
//! only when the name it is told changes.

mod adwaita;
mod colors;
mod rules;

pub use rules::Gtk;

use colors::Colors;
use nova_theme::{Mode, Theme};

/// What every generated theme's name starts with.
pub const PREFIX: &str = "NovaOS-";

/// The first line of every file written from this crate: a file that has
/// another is the user's own and is left alone.
pub const MARK: &str = "/* NovaOS writes this file from its theme; change this line to keep your own. */";

/// The name of the theme for `mode` with the accent `accent` (its id in the
/// tokens), e.g. `NovaOS-dark-violet`.
pub fn theme_name(mode: Mode, accent: &str) -> String {
    let mode = match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    };
    let accent: String = accent.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    format!("{PREFIX}{mode}-{accent}")
}

/// The stylesheet of a theme for `gtk` in `theme`'s colours (its chosen
/// accent) and `mode`.
pub fn theme_css(theme: &Theme, mode: Mode, gtk: Gtk) -> String {
    let base = match (gtk, mode) {
        (Gtk::Three, Mode::Light) => "Adwaita/gtk-contained.css",
        (Gtk::Three, Mode::Dark) => "Adwaita/gtk-contained-dark.css",
        (Gtk::Four, Mode::Light) => "Default/Default-light.css",
        (Gtk::Four, Mode::Dark) => "Default/Default-dark.css",
    };
    let c = Colors::new(theme, mode);
    format!(
        "{MARK}\n@import url(\"resource:///org/gtk/libgtk/theme/{base}\");\n{}{}",
        named_colors(&c),
        rules::widgets(&c, &theme.radius, &theme.fonts.ui, gtk)
    )
}

/// libadwaita apps' colours in both modes, for the user's `gtk-4.0/gtk.css`.
pub fn libadwaita_css(theme: &Theme) -> String {
    format!("{MARK}\n{}", adwaita::sheet(theme))
}

/// The colours apps ask the theme for by name (`@theme_bg_color` and the like).
fn named_colors(c: &Colors) -> String {
    use colors::css;
    let names = [
        ("theme_bg_color", c.bg),
        ("theme_fg_color", c.fg),
        ("theme_base_color", c.view),
        ("theme_text_color", c.fg),
        ("theme_selected_bg_color", c.accent[1]),
        ("theme_selected_fg_color", c.on_accent),
        ("insensitive_fg_color", c.fg2),
        ("borders", c.edge),
        ("accent_color", c.accent_text),
        ("accent_bg_color", c.accent[1]),
        ("accent_fg_color", c.on_accent),
        ("window_bg_color", c.bg),
        ("window_fg_color", c.fg),
        ("view_bg_color", c.view),
        ("view_fg_color", c.fg),
        ("headerbar_bg_color", c.bg),
        ("headerbar_fg_color", c.fg),
        ("popover_bg_color", c.popover),
        ("popover_fg_color", c.fg),
        ("dialog_bg_color", c.bg),
        ("dialog_fg_color", c.fg),
    ];
    names.iter().map(|(name, color)| format!("@define-color {name} {};\n", css(*color))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json");
        let base = Theme::load(path).expect("the tokens load");
        base.styled(&nova_theme::Appearance { accent: "violet".into(), ..Default::default() })
    }

    #[test]
    fn every_look_has_a_name_of_its_own() {
        assert_eq!(theme_name(Mode::Dark, "violet"), "NovaOS-dark-violet");
        assert_eq!(theme_name(Mode::Light, "in/../digo"), "NovaOS-light-indigo", "no path in a name");
        assert_ne!(theme_name(Mode::Light, "rose"), theme_name(Mode::Dark, "rose"));
    }

    #[test]
    fn a_theme_is_adwaita_with_novaos_over_it() {
        let t = theme();
        let three = theme_css(&t, Mode::Dark, Gtk::Three);
        assert!(three.starts_with(MARK));
        assert!(three.contains("Adwaita/gtk-contained-dark.css"));
        assert!(three.contains("messagedialog.csd .dialog-action-area button"), "GTK 3's message dialog buttons");
        let four = theme_css(&t, Mode::Light, Gtk::Four);
        assert!(four.contains("Default/Default-light.css"));
        assert!(!four.contains("-gtk-outline-radius"), "GTK 4 has no such property");
        // The chosen accent (violet's base) on the main button and selections.
        let accent = colors::css(t.accent.chosen[1]);
        assert!(three.contains(&format!("@define-color theme_selected_bg_color {accent};")));
        assert!(three.contains(&format!("border-color: {accent}; color: #ffffff;")), "the suggested action");
        assert!(three.contains("font-family: \"Inter\""));
    }

    #[test]
    fn the_light_and_dark_themes_differ_in_their_sheet() {
        let t = theme();
        let bg = |mode| colors::css(t.palette(mode).sheet);
        let light = theme_css(&t, Mode::Light, Gtk::Three);
        let dark = theme_css(&t, Mode::Dark, Gtk::Three);
        assert!(light.contains(&format!("@define-color theme_bg_color {};", bg(Mode::Light))));
        assert!(dark.contains(&format!("@define-color theme_bg_color {};", bg(Mode::Dark))));
    }

    #[test]
    fn libadwaita_gets_both_modes_and_switches_with_the_scheme() {
        let css = libadwaita_css(&theme());
        assert!(css.starts_with(MARK));
        assert_eq!(css.matches("--window-bg-color").count(), 2);
        assert!(css.contains("@media (prefers-color-scheme: dark)"));
        assert_eq!(css.matches('{').count(), css.matches('}').count());
    }

    #[test]
    fn braces_balance_in_every_sheet() {
        let t = theme();
        for mode in [Mode::Light, Mode::Dark] {
            for gtk in [Gtk::Three, Gtk::Four] {
                let css = theme_css(&t, mode, gtk);
                assert_eq!(css.matches('{').count(), css.matches('}').count(), "{mode:?} {gtk:?}");
            }
        }
    }
}
