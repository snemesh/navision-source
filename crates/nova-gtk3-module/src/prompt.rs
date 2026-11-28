// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password prompt of GNOME's keyring and of SSH keys (`gcr-prompter`'s
//! `GcrPromptDialog`, a plain `GtkDialog` with a grid of its own) laid out as
//! NovaOS's dialogs are: the key in a round badge at the top left, the
//! message as a heading and the description as a body beside it, the
//! password fields under them, the buttons as capsules at the right. The
//! title row goes: the heading says what the title did, and Cancel and Esc
//! close the prompt.

use crate::ffi::{children, Gtk, Ptr};
use crate::{buttons, class, debug, margins, ALIGN_START};
use std::ffi::{c_char, c_int, CStr};

/// The type GTK knows the prompt by.
const TYPE_NAME: &CStr = c"GcrPromptDialog";

/// What sits in a row of the prompt's grid: gcr's own places.
#[derive(Debug, PartialEq, Eq)]
pub enum Cell {
    Image,
    Message,
    Description,
    /// The label before a field (`Password:`, `Confirm:`).
    FieldLabel,
    /// A field, or the confirmation's strength bar under it: left as gcr made it.
    Field,
    Other,
}

/// The cell at `left`, `top` of gcr's grid.
pub fn cell(left: c_int, top: c_int) -> Cell {
    match (left, top) {
        (-1, 0) => Cell::Image,
        (0, 0) => Cell::Message,
        (0, 1) => Cell::Description,
        (0, 2 | 3) => Cell::FieldLabel,
        (1, 2..=4) => Cell::Field,
        _ => Cell::Other,
    }
}

/// `widget` is gcr's password prompt.
///
/// # Safety
/// `widget` is a live `GObject`.
pub unsafe fn is_prompt(g: &Gtk, widget: Ptr) -> bool {
    let name = (g.type_name)(widget);
    !name.is_null() && CStr::from_ptr(name) == TYPE_NAME
}

/// The prompt `dialog` as NovaOS lays a dialog out.
///
/// # Safety
/// `dialog` is a live `GcrPromptDialog` being realized, on GTK's thread.
pub unsafe fn lay_out(g: &Gtk, dialog: Ptr) {
    debug("laying out a password prompt");
    class(g, dialog, c"nova-dialog");
    class(g, dialog, c"nova-prompt");
    let content = (g.content_area)(dialog);
    let grid = if content.is_null() { None } else { children(g, content).into_iter().find(|&w| (g.type_is_a)(w, (g.grid_type)()) != 0) };
    if let Some(grid) = grid {
        lay_out_grid(g, grid);
    }
    buttons(g, dialog);
}

/// `widget` is the title row GTK made for a prompt: GTK makes it itself,
/// later than the prompt is realized, and keeps it from
/// `gtk_window_get_titlebar`.
///
/// # Safety
/// `widget` is a live `GtkWidget`.
pub unsafe fn is_prompt_title(g: &Gtk, widget: Ptr) -> bool {
    let name = (g.type_name)(widget);
    if name.is_null() || CStr::from_ptr(name) != c"GtkHeaderBar" {
        return false;
    }
    let top = (g.toplevel)(widget);
    !top.is_null() && top != widget && is_prompt(g, top) && (g.has_class)((g.style_context)(widget), c"titlebar".as_ptr()) != 0
}

unsafe fn lay_out_grid(g: &Gtk, grid: Ptr) {
    class(g, grid, c"nova-prompt-grid");
    // GTK's own border and gaps give way to the theme's.
    (g.border_width)(grid, 0);
    (g.row_spacing)(grid, 10);
    let cells: Vec<(Ptr, Cell)> = children(g, grid)
        .into_iter()
        .map(|w| {
            let (mut left, mut top): (c_int, c_int) = (0, 0);
            (g.child_get)(grid, w, c"left-attach".as_ptr(), &mut left as *mut c_int, c"top-attach".as_ptr(), &mut top as *mut c_int, std::ptr::null::<c_char>());
            (w, cell(left, top))
        })
        .collect();
    for (w, cell) in cells {
        match cell {
            Cell::Image => {
                (g.set_valign)(w, ALIGN_START);
                class(g, w, c"nova-badge");
            }
            Cell::Message | Cell::Description => {
                if cell == Cell::Message {
                    // GTK's own bold and size give way to the heading's.
                    (g.set_attributes)(w, std::ptr::null_mut());
                }
                (g.set_xalign)(w, 0.0);
                margins(g, w, 0);
                class(g, w, if cell == Cell::Message { c"nova-heading" } else { c"nova-body" });
            }
            Cell::FieldLabel => class(g, w, c"nova-field-label"),
            Cell::Field | Cell::Other => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gcrs_grid_is_read_by_its_places() {
        assert_eq!(cell(-1, 0), Cell::Image);
        assert_eq!(cell(0, 0), Cell::Message);
        assert_eq!(cell(0, 1), Cell::Description);
        assert_eq!(cell(0, 2), Cell::FieldLabel, "Password:");
        assert_eq!(cell(1, 2), Cell::Field, "the password");
        assert_eq!(cell(0, 3), Cell::FieldLabel, "Confirm:");
        assert_eq!(cell(1, 3), Cell::Field, "the confirmation");
        assert_eq!(cell(1, 4), Cell::Field, "its strength");
        assert_eq!(cell(0, 5), Cell::Other, "the warning");
        assert_eq!(cell(0, 6), Cell::Other, "the choice");
    }
}
