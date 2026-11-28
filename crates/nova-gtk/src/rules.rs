// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rules for the widgets every GTK theme of NovaOS restyles, over GTK's own
//! Adwaita: windows and dialogs on the sheet, capsule buttons (the accent's
//! gradient for the main one), grooved entries, the accent for selections,
//! switches, checks and progress, rounded popovers and menus. The few
//! nodes GTK 3 and GTK 4 name differently are [`Gtk`]'s.

use crate::colors::{css, gradient, Colors};
use nova_theme::{Color, Radius};
use std::fmt::Write;

/// The GTK a stylesheet is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gtk {
    Three,
    Four,
}

/// The rules for `c`, corners by `r`, text in `font`.
pub(crate) fn widgets(c: &Colors, r: &Radius, font: &str, gtk: Gtk) -> String {
    let mut out = String::new();
    let (bg, fg, fg2, view, popover, field) = (css(c.bg), css(c.fg), css(c.fg2), css(c.view), css(c.popover), css(c.field));
    let (line, edge, edge_in, rim, shadow, shadow_soft, hover, track) =
        (css(c.line), css(c.edge), css(c.edge_in), css(c.rim), css(c.shadow), css(c.shadow_soft), css(c.hover), css(c.track));
    let (acc, on_acc, acc_text) = (css(c.accent[1]), css(c.on_accent), css(c.accent_text));
    let acc_ring = css(c.accent[1].with_alpha(0.35));
    let acc_glow = css(c.accent[1].with_alpha(0.45));
    let button = gradient(c.button);
    let pressed = gradient([c.button[1], c.button[1]]);
    let accent = gradient(c.accent);
    let danger = gradient(c.danger);
    let danger_glow = css(c.danger[1].with_alpha(0.45));
    let tooltip = css(if c.dark { Color::rgba(0.02, 0.03, 0.08, 0.92) } else { Color::rgba(0.11, 0.12, 0.2, 0.92) });
    let (control, row, inner) = (r.control, r.row, r.inner);
    let _ = write!(
        out,
        r#"
/* Windows and dialogs: the sheet, NovaOS's text. */
window, .background, dialog, messagedialog, assistant {{ background-color: {bg}; color: {fg}; font-family: "{font}"; }}
label.dim-label, .dim-label {{ color: {fg2}; opacity: 1; }}
link, *:link {{ color: {acc_text}; }}
headerbar, .titlebar:not(headerbar) {{ background-image: none; background-color: {bg}; color: {fg}; border-bottom: 1px solid {line}; box-shadow: none; }}
headerbar:backdrop, .titlebar:backdrop {{ background-color: {bg}; }}
headerbar {{ min-height: 42px; padding: 0 10px 0 16px; }}
headerbar .title {{ font-size: 13px; font-weight: 600; }}
/* Window buttons: NovaOS's round controls of 28 px. */
headerbar button.titlebutton, windowcontrols > button {{ min-width: 28px; min-height: 28px; padding: 0; margin: 0 0 0 6px; border-radius: 999px; border: 1px solid {edge_in};
  background-image: {button}; box-shadow: inset 0 1px {rim}; color: {fg2}; }}
headerbar button.titlebutton:hover, windowcontrols > button:hover {{ color: {fg}; background-image: linear-gradient(to bottom, {hover}, {hover}), {button}; }}
headerbar .subtitle {{ color: {fg2}; }}
separator {{ background-color: {line}; }}

/* Buttons: capsules of the kit's material, the main one in the accent. */
button {{ min-height: 24px; padding: 4px 14px; border-radius: 999px; border: 1px solid {edge}; background-image: {button}; background-color: transparent;
  box-shadow: inset 0 1px {rim}, 0 1px 2px {shadow_soft}; color: {fg}; text-shadow: none; -gtk-icon-shadow: none; font-weight: 600; }}
button:hover {{ background-image: linear-gradient(to bottom, {hover}, {hover}), {button}; }}
button:active, button:checked {{ background-image: {pressed}; box-shadow: inset 0 1px 2px {shadow_soft}; }}
button:disabled {{ background-image: {button}; color: {fg2}; box-shadow: none; }}
button.flat, button.image-button.flat, headerbar button.flat {{ background-image: none; background-color: transparent; border-color: transparent; box-shadow: none; }}
button.flat:hover {{ background-color: {hover}; }}
button.suggested-action, button.default:not(.flat) {{ background-image: {accent}; border-color: {acc}; color: {on_acc}; box-shadow: inset 0 1px rgba(255, 255, 255, 0.35), 0 4px 10px -4px {acc_glow}; }}
button.suggested-action:hover {{ background-image: linear-gradient(to bottom, rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.10)), {accent}; }}
button.destructive-action {{ background-image: {danger}; border-color: {danger_base}; color: {on_acc}; box-shadow: inset 0 1px rgba(255, 255, 255, 0.35), 0 4px 10px -4px {danger_glow}; }}
.linked > button, .linked > entry {{ border-radius: {control}px; }}

/* Entries: a groove with the accent's ring when focused. */
entry {{ min-height: 32px; padding-left: 10px; padding-right: 10px; border-radius: {control}px; border: 1px solid {edge_in}; background-image: none;
  background-color: {field}; color: {fg}; box-shadow: inset 0 1px 1px {shadow_soft}; caret-color: {acc}; }}
entry:focus, entry:focus-within {{ border-color: {acc}; box-shadow: 0 0 0 2px {acc_ring}; }}
entry:disabled {{ color: {fg2}; }}

/* What is chosen is the accent. */
selection, *:selected, row:selected, treeview.view:selected, .view:selected, iconview:selected, flowboxchild:selected {{ background-color: {acc}; color: {on_acc}; }}
row:hover:not(:selected) {{ background-color: {hover}; }}
.view, treeview.view, iconview, textview text, list, listview, listbox, columnview {{ background-color: {view}; color: {fg}; }}
.sidebar, placessidebar, placessidebar list, stacksidebar, .navigation-sidebar {{ background-color: {bg}; color: {fg}; border-color: {line}; }}
/* The kit's side list: rows of 36 px, the chosen one tinted with the accent. */
placessidebar row, stacksidebar row, .navigation-sidebar > row {{ min-height: 36px; margin: 1px 8px; padding: 0 8px; border-radius: 11px; }}
placessidebar row:selected, stacksidebar row:selected, .navigation-sidebar > row:selected {{ background-color: {side_on}; color: {fg}; }}
placessidebar row:selected image, placessidebar row:selected label {{ color: {fg}; }}
placessidebar row:hover:not(:selected) {{ background-color: {hover}; }}
treeview.view header button, columnview > header > button {{ background-image: none; background-color: {view}; color: {fg2}; border-radius: 0; box-shadow: none; border-color: {line}; font-weight: 600; }}
paned > separator {{ background-color: {line}; background-image: none; }}
switch {{ border-radius: 999px; border: 1px solid {edge}; background-image: none; background-color: {track}; color: transparent; }}
switch:checked {{ background-color: {acc}; border-color: {acc}; }}
switch slider {{ border-radius: 999px; border: 1px solid {edge}; background-image: linear-gradient(to bottom, #ffffff, #ffffff); box-shadow: 0 1px 3px {shadow}; }}
check:checked, radio:checked, check:indeterminate, radio:indeterminate {{ background-image: {accent}; border-color: {acc}; color: {on_acc}; }}
progressbar progress, scale highlight, levelbar block.filled {{ background-image: {accent}; border-color: {acc}; }}
progressbar trough, scale trough, levelbar trough {{ background-image: none; background-color: {track}; border-color: transparent; }}
scale slider {{ background-image: linear-gradient(to bottom, #ffffff, #ffffff); border: 1px solid {edge}; box-shadow: 0 1px 3px {shadow}; }}
notebook > header tab:checked {{ box-shadow: inset 0 -2px {acc}; }}
scrollbar slider {{ border-radius: 999px; background-color: {scroll}; }}
scrollbar slider:hover {{ background-color: {scroll_hover}; }}

/* Popovers, menus and tooltips: rounded sheets of their own. */
popover.background, popover > contents, popover > arrow {{ background-color: {popover}; color: {fg}; border-color: {edge}; }}
popover.background, popover > contents {{ border-radius: {row}px; }}
menu, .menu, .context-menu {{ background-color: {popover}; color: {fg}; border-radius: {row}px; padding: 4px; }}
menuitem:hover, popover modelbutton:hover {{ background-color: {acc}; color: {on_acc}; border-radius: 8px; }}
tooltip, tooltip.background {{ background-color: {tooltip}; color: #ffffff; border-radius: 8px; }}
frame > border, .frame {{ border-color: {line}; border-radius: {inner}px; }}
"#,
        danger_base = css(c.danger[1]),
        side_on = css(c.accent[1].with_alpha(0.13)),
        scroll = css(c.fg.with_alpha(0.32)),
        scroll_hover = css(c.fg.with_alpha(0.5)),
    );
    out.push_str(&match gtk {
        Gtk::Three => three(c),
        Gtk::Four => four(c),
    });
    out
}

/// GTK 3: the message dialog's row of buttons as capsules apart (Adwaita
/// joins them into one bar), its focus outline, and the kit's dialog for
/// the dialogs `nova-gtk3-module` lays out: a round badge at the top left,
/// a heading and a body beside it, capsules of 40 px at the right. The
/// keyring's password prompt (`nova-prompt`) is that dialog with its fields
/// across the width under the text.
fn three(c: &Colors) -> String {
    let (bg, fg, fg2, ring) = (css(c.bg), css(c.fg), css(c.fg2), css(c.accent[1].with_alpha(0.6)));
    let on = css(c.on_accent);
    let warning = [c.warning.mix(nova_theme::Color::WHITE, 0.3), c.warning];
    let badge = |name: &str, colors: [Color; 2]| {
        format!(
            ".nova-dialog image.{name} {{ min-width: 44px; min-height: 44px; border-radius: 999px; background-image: {}; color: {on}; -gtk-icon-style: symbolic; -gtk-icon-transform: scale(0.5); box-shadow: 0 6px 14px -6px {}; }}\n",
            gradient(colors),
            css(colors[1].with_alpha(0.6))
        )
    };
    let badges = badge("nova-badge", c.accent) + &badge("nova-badge-warning", warning) + &badge("nova-badge-danger", c.danger);
    format!(
        r#"
messagedialog.nova-dialog .nova-no-title {{ min-height: 0; padding: 0; margin: 0; border: none; background-color: {bg}; }}
messagedialog.nova-dialog .dialog-vbox {{ margin: 0; padding: 0; }}
messagedialog.nova-dialog box.nova-message-row {{ margin: 22px 22px 0; padding: 0; }}
messagedialog.nova-dialog box.nova-message-row image {{ margin: 0; }}
messagedialog.nova-dialog label.nova-heading {{ font-size: 15px; font-weight: 600; color: {fg}; margin: 3px 0 0; }}
messagedialog.nova-dialog label.nova-body {{ font-size: 13px; color: {fg2}; margin: 2px 0 0; }}
{badges}messagedialog.nova-dialog.csd .dialog-action-area {{ margin: 14px 22px 22px; }}
messagedialog.nova-dialog.csd .dialog-action-area button, messagedialog.nova-dialog.csd .dialog-action-area button:first-child, messagedialog.nova-dialog.csd .dialog-action-area button:last-child {{
  min-height: 40px; padding: 0 20px; margin: 0; }}

dialog.nova-prompt.csd, dialog.nova-prompt.csd decoration {{ border-radius: 16px; }}
dialog.nova-prompt .dialog-vbox {{ margin: 0; padding: 0; }}
dialog.nova-prompt grid.nova-prompt-grid {{ margin: 22px 22px 0; padding: 0; }}
dialog.nova-prompt grid.nova-prompt-grid image.nova-badge {{ margin: 0 2px 0 0; }}
dialog.nova-prompt label.nova-heading {{ font-size: 15px; font-weight: 600; color: {fg}; margin: 3px 0 0; }}
dialog.nova-prompt label.nova-body {{ font-size: 13px; color: {fg2}; margin: 0 0 4px; }}
dialog.nova-prompt label.nova-field-label {{ font-size: 13px; color: {fg2}; }}
dialog.nova-prompt entry {{ min-height: 34px; min-width: 260px; }}
dialog.nova-prompt.csd .dialog-action-area {{ border-top-style: none; margin: 18px 22px 22px; }}
dialog.nova-prompt.csd .dialog-action-area button, dialog.nova-prompt.csd .dialog-action-area button:first-child, dialog.nova-prompt.csd .dialog-action-area button:last-child {{
  min-height: 34px; min-width: 64px; padding: 0 18px; margin: 0; border-style: solid; border-radius: 999px; -gtk-outline-radius: 999px; }}

messagedialog .titlebar {{ background-color: {bg}; border: none; }}
messagedialog.csd .dialog-action-area {{ border-top-style: none; margin: 6px 16px 16px; }}
messagedialog.csd .dialog-action-area button, messagedialog.csd .dialog-action-area button:first-child, messagedialog.csd .dialog-action-area button:last-child {{
  min-height: 34px; padding: 0 16px; margin: 0 4px; border-style: solid; border-radius: 999px; -gtk-outline-radius: 999px; }}
messagedialog .dialog-vbox label {{ margin-left: 4px; margin-right: 4px; }}
*:focus {{ outline-color: {ring}; }}
button:focus {{ -gtk-outline-radius: 999px; }}
"#
    )
}

/// GTK 4: its message dialogs' button row.
fn four(c: &Colors) -> String {
    let ring = css(c.accent[1].with_alpha(0.6));
    format!(
        r#"
window.dialog.message .dialog-action-area {{ border-top-style: none; margin: 6px 16px 16px; border-spacing: 8px; }}
window.dialog.message .dialog-action-area > button {{ min-height: 34px; padding: 0 16px; border-radius: 999px; border-style: solid; }}
*:focus-visible {{ outline-color: {ring}; }}
"#
    )
}
