// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! libadwaita's colours in NovaOS's: the CSS variables its stylesheet is
//! made of, for light and for dark (`prefers-color-scheme`, which follows
//! the desktop's colour scheme as it changes). libadwaita ignores GTK
//! themes; it reads these from the user's own `gtk-4.0/gtk.css`.

use crate::colors::{css, Colors};
use nova_theme::{Mode, Theme};
use std::fmt::Write;

/// The variables for `mode`.
fn vars(c: &Colors) -> String {
    let mut out = String::new();
    let rows = [
        ("accent-bg-color", c.accent[1]),
        ("accent-fg-color", c.on_accent),
        ("accent-color", c.accent_text),
        ("destructive-bg-color", c.danger[1]),
        ("destructive-fg-color", c.on_accent),
        ("success-color", c.success),
        ("warning-color", c.warning),
        ("window-bg-color", c.bg),
        ("window-fg-color", c.fg),
        ("view-bg-color", c.view),
        ("view-fg-color", c.fg),
        ("headerbar-bg-color", c.bg),
        ("headerbar-fg-color", c.fg),
        ("headerbar-backdrop-color", c.bg),
        ("sidebar-bg-color", c.bg),
        ("sidebar-fg-color", c.fg),
        ("card-bg-color", c.view),
        ("card-fg-color", c.fg),
        ("dialog-bg-color", c.bg),
        ("dialog-fg-color", c.fg),
        ("popover-bg-color", c.popover),
        ("popover-fg-color", c.fg),
        ("thumbnail-bg-color", c.view),
        ("thumbnail-fg-color", c.fg),
        // NovaOS's own, for its button material below.
        ("nova-button-top", c.button[0]),
        ("nova-button-bottom", c.button[1]),
        ("nova-accent-top", c.accent[0]),
        ("nova-danger-top", c.danger[0]),
        ("nova-edge", c.edge),
        ("nova-rim", c.rim),
        ("nova-shadow-soft", c.shadow_soft),
    ];
    for (name, color) in rows {
        let _ = writeln!(out, "  --{name}: {};", css(color));
    }
    out
}

/// libadwaita's alerts as NovaOS's dialogs: the kit's corners, and its
/// capsules of button material, the main one in the accent.
const ALERTS: &str = "window.messagedialog.csd, window.dialog-window.alert.csd, dialog-host > dialog.alert sheet { border-radius: 26px; }
window.messagedialog .response-area > button, dialog.alert .response-area > button { min-height: 20px; padding: 10px 20px; border-radius: 999px; font-weight: 600;
  background-image: linear-gradient(to bottom, var(--nova-button-top), var(--nova-button-bottom)); border: 1px solid var(--nova-edge);
  box-shadow: inset 0 1px var(--nova-rim), 0 1px 2px var(--nova-shadow-soft); }
window.messagedialog .response-area > button.suggested, dialog.alert .response-area > button.suggested {
  background-image: linear-gradient(to bottom, var(--nova-accent-top), var(--accent-bg-color)); border-color: var(--accent-bg-color); color: var(--accent-fg-color); }
window.messagedialog .response-area > button.destructive, dialog.alert .response-area > button.destructive {
  background-image: linear-gradient(to bottom, var(--nova-danger-top), var(--destructive-bg-color)); border-color: var(--destructive-bg-color); color: var(--destructive-fg-color); }
";

/// The sheet for libadwaita apps in both modes, text in the theme's face.
pub(crate) fn sheet(theme: &Theme) -> String {
    let (light, dark) = (Colors::new(theme, Mode::Light), Colors::new(theme, Mode::Dark));
    format!(
        ":root {{\n{}}}\n@media (prefers-color-scheme: dark) {{\n  :root {{\n{}  }}\n}}\nwindow {{ font-family: \"{}\"; }}\nwindow.messagedialog .message-area .heading-bin label, dialog.alert .message-area .heading-bin label {{ font-size: 15px; font-weight: 600; }}\nwindow.messagedialog .message-area > .body, dialog.alert .message-area > .body {{ font-size: 13px; }}\n{alerts}",
        vars(&light),
        vars(&dark).lines().map(|l| format!("  {l}\n")).collect::<String>(),
        theme.fonts.ui,
        alerts = ALERTS
    )
}
