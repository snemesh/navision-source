// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GTK 3 module NovaOS loads into the GTK 3 apps it starts (`GTK_MODULES`):
//! their message dialogs — Electron's «Claude еще работает», a GTK app's
//! «Save changes?» — are laid out as NovaOS's own dialogs are. The icon is a
//! round badge at the top left; the title and the text beside it are a
//! heading and a body, both from the left edge; the buttons are capsules
//! sized by their labels at the right. NovaOS's GTK theme
//! (`nova-gtk`) draws what the classes set here name. The window's own
//! title row goes, as a NovaOS dialog has none. The keyring's password
//! prompt (`gcr-prompter`) is laid out the same way ([`prompt`]).
//!
//! A dialog over a modal window is made modal too. GTK gives its input to
//! the topmost modal window of an app and drops the rest: an error box the
//! app opened as not modal over its modal dialog (xdg-desktop-portal-gtk's
//! «Failed to start Software» over «Open With…») could never be answered,
//! not even closed. This holds whatever the theme.
//!
//! Nothing else of the app is touched; a dialog is left as GTK made it
//! while the theme is not NovaOS's (the look switched off in Settings), and
//! a GTK without the functions it needs ([`ffi`]) is left as it is.

mod ffi;
mod prompt;

use ffi::{children, gtk, Gtk, Ptr};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};

/// GTK's names for what is set here.
const ALIGN_START: c_int = 1;
const ALIGN_END: c_int = 2;
const JUSTIFY_LEFT: c_int = 0;
const BUTTONBOX_END: c_int = 4;

/// With `NOVA_GTK_MODULE_DEBUG` set, what the module does goes to stderr.
fn debug(what: &str) {
    if std::env::var_os("NOVA_GTK_MODULE_DEBUG").is_some() {
        eprintln!("nova-gtk3-module: {what}");
    }
}

/// The badge's class for a `GtkMessageType`: info and question in the
/// accent, warning and error in their own colours.
pub fn badge_class(message_type: c_int) -> &'static CStr {
    match message_type {
        1 => c"nova-badge-warning",
        3 => c"nova-badge-danger",
        _ => c"nova-badge",
    }
}

/// GTK calls this when it loads the module.
///
/// # Safety
/// Called by GTK 3 on its main thread after `gtk_init`.
#[no_mangle]
pub unsafe extern "C" fn gtk_module_init(_argc: *mut c_int, _argv: *mut *mut *mut c_char) {
    let Some(g) = gtk() else {
        debug("GTK 3's functions are not all there: nothing is done");
        return;
    };
    // A class's signals exist once the class is: GtkWidget's may not be yet.
    let widget = (g.widget_type)();
    (g.class_ref)(widget);
    let realize = (g.signal_lookup)(c"realize".as_ptr(), widget);
    let hook = if realize != 0 { (g.add_hook)(realize, 0, on_realize, std::ptr::null_mut(), std::ptr::null_mut()) } else { 0 };
    debug(&format!("loaded: realize signal {realize}, hook {hook}"));
}

/// Every widget that is realized passes here; message dialogs are laid out once.
unsafe extern "C" fn on_realize(_hint: Ptr, n: c_uint, values: *const c_void, _data: Ptr) -> c_int {
    let Some(g) = gtk() else { return 0 };
    if n > 0 && !values.is_null() {
        let widget = (g.peek_pointer)(values);
        if !widget.is_null() && (g.type_is_a)(widget, (g.dialog_type)()) != 0 {
            modal_over_modal(g, widget);
        }
        if !widget.is_null() && (g.type_is_a)(widget, (g.message_dialog_type)()) != 0 && (g.get_data)(widget, c"nova-laid-out".as_ptr()).is_null() && novaos_theme(g) {
            (g.set_data)(widget, c"nova-laid-out".as_ptr(), 1usize as Ptr);
            lay_out(g, widget);
        }
        if !widget.is_null() && prompt::is_prompt(g, widget) && (g.get_data)(widget, c"nova-laid-out".as_ptr()).is_null() && novaos_theme(g) {
            (g.set_data)(widget, c"nova-laid-out".as_ptr(), 1usize as Ptr);
            prompt::lay_out(g, widget);
        }
        if !widget.is_null() && prompt::is_prompt_title(g, widget) && novaos_theme(g) {
            debug("the prompt's title row goes");
            (g.hide)(widget);
        }
    }
    // Keep the hook for the next ones.
    1
}

/// A dialog over a modal window takes the input from it ([`needs_modal`]).
unsafe fn modal_over_modal(g: &Gtk, dialog: Ptr) {
    let parent = (g.transient_for)(dialog);
    let parent_modal = !parent.is_null() && (g.get_modal)(parent) != 0;
    if needs_modal((g.get_modal)(dialog) != 0, parent_modal) {
        debug("a dialog over a modal window is made modal");
        (g.set_modal)(dialog, 1);
    }
}

/// Whether a dialog must be made modal: it is not, and the window it is
/// over is.
pub fn needs_modal(modal: bool, parent_modal: bool) -> bool {
    !modal && parent_modal
}

/// GTK's theme now is one of NovaOS's (`NovaOS-…`).
unsafe fn novaos_theme(g: &Gtk) -> bool {
    // GTK_THEME, when set, is the theme whatever the settings say.
    if let Some(theme) = std::env::var_os("GTK_THEME") {
        return theme.to_string_lossy().starts_with("NovaOS-");
    }
    let settings = (g.settings)();
    if settings.is_null() {
        return false;
    }
    let mut name: *mut c_char = std::ptr::null_mut();
    (g.object_get)(settings, c"gtk-theme-name".as_ptr(), &mut name as *mut *mut c_char, std::ptr::null::<c_char>());
    if name.is_null() {
        return false;
    }
    let ours = is_novaos_theme(CStr::from_ptr(name));
    (g.free)(name.cast());
    ours
}

/// A theme name NovaOS writes (`nova_gtk::theme_name`).
pub fn is_novaos_theme(name: &CStr) -> bool {
    name.to_bytes().starts_with(b"NovaOS-")
}

unsafe fn margins(g: &Gtk, widget: Ptr, px: c_int) {
    (g.margin_start)(widget, px);
    (g.margin_end)(widget, px);
    (g.margin_top)(widget, px);
    (g.margin_bottom)(widget, px);
}

unsafe fn class(g: &Gtk, widget: Ptr, name: &CStr) {
    (g.add_class)((g.style_context)(widget), name.as_ptr());
}

/// The message dialog `dialog` as NovaOS lays a dialog out.
unsafe fn lay_out(g: &Gtk, dialog: Ptr) {
    debug("laying out a message dialog");
    class(g, dialog, c"nova-dialog");
    let mut message_type: c_int = 0;
    (g.object_get)(dialog, c"message-type".as_ptr(), &mut message_type as *mut c_int, std::ptr::null::<c_char>());
    // The title and the text from the left edge: a heading, then the body.
    let area = (g.message_area)(dialog);
    if !area.is_null() {
        let labels: Vec<Ptr> = children(g, area).into_iter().filter(|w| (g.type_is_a)(*w, (g.label_type)()) != 0).collect();
        for (i, label) in labels.into_iter().enumerate() {
            (g.set_xalign)(label, 0.0);
            (g.set_justify)(label, JUSTIFY_LEFT);
            (g.set_halign)(label, ALIGN_START);
            if i == 0 {
                // GTK's own bold and size give way to the heading's.
                (g.set_attributes)(label, std::ptr::null_mut());
                class(g, label, c"nova-heading");
            } else {
                class(g, label, c"nova-body");
            }
        }
    }
    let image = (g.message_image)(dialog);
    if !image.is_null() {
        (g.set_valign)(image, ALIGN_START);
        class(g, image, badge_class(message_type));
    }
    buttons(g, dialog);
    // The row of the badge and the text: from the left edge.
    let row = if area.is_null() { std::ptr::null_mut() } else { (g.get_parent)(area) };
    if !row.is_null() {
        class(g, row, c"nova-message-row");
        // GTK's own margins and gaps give way to the theme's.
        margins(g, row, 0);
        (g.set_spacing)(row, 14);
        (g.set_spacing)(area, 4);
    }
    let titlebar = (g.titlebar)(dialog);
    if !titlebar.is_null() {
        class(g, titlebar, c"nova-no-title");
        for w in children(g, titlebar) {
            if (g.type_is_a)(w, (g.label_type)()) != 0 {
                (g.hide)(w);
            }
        }
    }
}

/// The dialog's buttons sized by their labels, at the right, the main one last.
pub(crate) unsafe fn buttons(g: &Gtk, dialog: Ptr) {
    let actions = (g.action_area)(dialog);
    if !actions.is_null() {
        (g.set_layout)(actions, BUTTONBOX_END);
        (g.set_homogeneous)(actions, 0);
        (g.set_spacing)(actions, 8);
        (g.set_halign)(actions, ALIGN_END);
        let buttons = children(g, actions);
        for &button in &buttons {
            (g.set_non_homogeneous)(actions, button, 1);
        }
        // The main button last, at the right edge, as on a Mac.
        let main = buttons.iter().copied().find(|&b| {
            let style = (g.style_context)(b);
            (g.has_default)(b) != 0 || (g.has_class)(style, c"default".as_ptr()) != 0 || (g.has_class)(style, c"suggested-action".as_ptr()) != 0
        });
        if let Some(main) = main {
            (g.reorder)(actions, main, -1);
        }
        debug(&format!("buttons laid out {}", (g.get_layout)(actions)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_take_the_colour_of_the_message() {
        assert_eq!(badge_class(0), c"nova-badge", "info");
        assert_eq!(badge_class(2), c"nova-badge", "question");
        assert_eq!(badge_class(1), c"nova-badge-warning");
        assert_eq!(badge_class(3), c"nova-badge-danger");
    }

    #[test]
    fn a_dialog_over_a_modal_window_becomes_modal() {
        assert!(needs_modal(false, true), "the portal's error box over «Open With…»");
        assert!(!needs_modal(true, true), "already modal");
        assert!(!needs_modal(false, false), "over an ordinary window: left as the app made it");
    }

    #[test]
    fn only_novaos_themes_get_the_layout() {
        assert!(is_novaos_theme(c"NovaOS-dark-violet"));
        assert!(!is_novaos_theme(c"Adwaita"));
        assert!(!is_novaos_theme(c"Yaru"));
    }

    #[test]
    fn without_gtk_in_the_process_nothing_is_done() {
        // The test binary has no GTK: the module finds nothing and stays out of the way.
        assert!(gtk().is_none());
        // SAFETY: GTK would pass these; without GTK the call returns at once.
        unsafe { gtk_module_init(std::ptr::null_mut(), std::ptr::null_mut()) };
    }
}
