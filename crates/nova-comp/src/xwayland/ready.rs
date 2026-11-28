// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a new X server is told from the start: XSETTINGS for the scale and
//! the GTK theme, NovaOS's cursor and the current selections.

use super::idle::IDLE_EXIT;
use crate::state::NovaState;
use smithay::{wayland::selection::SelectionTarget, xwayland::xwm::settings::Value};

impl NovaState {
    /// Tell the new X server what X11 apps should know from the start.
    pub(super) fn xwayland_ready(&mut self) {
        let scale = self.x11_scale();
        let selections = self.xwayland.selections.clone();
        self.push_xsettings();
        let Some(wm) = self.xwayland.wms.running() else { return };
        // The pointer over X11 windows that set none: NovaOS's own arrow.
        let px = (nova_render::CURSOR_SIZE as f64 * scale).round() as u16;
        let hotspot = nova_render::CURSOR_HOTSPOT;
        let hotspot = ((hotspot.0 as f64 * scale).round() as u16, (hotspot.1 as f64 * scale).round() as u16);
        if let Err(err) = wm.set_cursor(&x_cursor(px), (px, px).into(), hotspot.into()) {
            tracing::warn!(%err, "cannot set the X11 cursor");
        }
        for (target, mime_types) in [SelectionTarget::Clipboard, SelectionTarget::Primary].into_iter().zip(selections) {
            if mime_types.is_some() {
                if let Err(err) = wm.new_selection(target, mime_types) {
                    tracing::warn!(%err, ?target, "cannot offer the selection to X11 apps");
                }
            }
        }
        tracing::info!("Xwayland is ready");
        // A client that never opens a window (xrandr, xdotool) is all
        // there may be.
        self.check_x11_idle_in(IDLE_EXIT);
    }
}

impl NovaState {
    /// Tell the X server's GTK apps the scale and NovaOS's GTK theme
    /// (`crate::programs::look`); without an X server, nothing.
    pub fn push_xsettings(&mut self) {
        // Xwayland's own scale, not the monitor's now: GTK must keep drawing
        // at the scale its pixels are taken at.
        let scale = self.x11_scale();
        let theme = self.app_look.theme_name();
        let Some(wm) = self.xwayland.wms.running() else { return };
        let mut settings: Vec<(String, Value)> = xsettings(scale).into_iter().map(|(name, value)| (name.to_owned(), Value::Integer(value))).collect();
        if let Some(theme) = theme {
            settings.push(("Net/ThemeName".into(), Value::String(theme)));
        }
        if let Err(err) = wm.set_xsettings(settings.into_iter()) {
            tracing::warn!(%err, "cannot set XSETTINGS");
        }
    }
}

/// XSETTINGS for an output `scale`: GTK scales its widgets by a whole
/// factor and makes up the rest with the font DPI (at 1.5: widgets 1×,
/// text 1.5×); Chrome and Electron follow GTK's settings.
fn xsettings(scale: f64) -> Vec<(&'static str, i32)> {
    let factor = scale.floor().max(1.0);
    vec![
        ("Xft/DPI", (96.0 * 1024.0 * scale).round() as i32),
        ("Gdk/WindowScalingFactor", factor as i32),
        ("Gdk/UnscaledDPI", (96.0 * 1024.0 * scale / factor).round() as i32),
        // GTK multiplies the cursor size by its factor itself.
        ("Gtk/CursorThemeSize", (24.0 * scale / factor).round() as i32),
    ]
}

/// NovaOS's arrow as an X cursor image of `px`×`px`: premultiplied, in
/// the X server's byte order (BGRA, which `cursor_pixels` gives).
fn x_cursor(px: u16) -> Vec<u8> {
    nova_render::cursor_pixels(px as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xsettings_tell_toolkits_the_scale() {
        let get = |scale, name| xsettings(scale).into_iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(get(2.0, "Xft/DPI"), 192 * 1024);
        assert_eq!(get(2.0, "Gdk/WindowScalingFactor"), 2);
        assert_eq!(get(2.0, "Gdk/UnscaledDPI"), 96 * 1024);
        // A fractional scale: whole widgets, fonts make up the rest.
        assert_eq!(get(1.5, "Gdk/WindowScalingFactor"), 1);
        assert_eq!(get(1.5, "Gdk/UnscaledDPI"), 144 * 1024);
        assert_eq!(get(1.0, "Gtk/CursorThemeSize"), 24);
    }
}
