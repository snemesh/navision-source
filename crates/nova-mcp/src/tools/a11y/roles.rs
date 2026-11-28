// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! AT-SPI role names by number (`AtspiRole`), for apps that answer
//! `GetRole` but not `GetRoleName` (AccessKit's adapter, which NovaOS's
//! own apps use).

/// `ATSPI_ROLE_*` 0..=129, as at-spi2-core names them.
const NAMES: [&str; 130] = [
    "invalid", "accelerator label", "alert", "animation", "arrow", "calendar", "canvas", "check box", "check menu item",
    "color chooser", "column header", "combo box", "date editor", "desktop icon", "desktop frame", "dial",
    "dialog", "directory pane", "drawing area", "file chooser", "filler", "focus traversable", "font chooser",
    "frame", "glass pane", "html container", "icon", "image", "internal frame", "label", "layered pane", "list",
    "list item", "menu", "menu bar", "menu item", "option pane", "page tab", "page tab list", "panel", "password text",
    "popup menu", "progress bar", "button", "radio button", "radio menu item", "root pane", "row header", "scroll bar",
    "scroll pane", "separator", "slider", "spin button", "split pane", "status bar", "table", "table cell",
    "table column header", "table row header", "tearoff menu item", "terminal", "text", "toggle button", "tool bar",
    "tool tip", "tree", "tree table", "unknown", "viewport", "window", "extended", "header", "footer", "paragraph",
    "ruler", "application", "autocomplete", "editbar", "embedded", "entry", "chart", "caption", "document frame",
    "heading", "page", "section", "redundant object", "form", "link", "input method window", "table row", "tree item",
    "document spreadsheet", "document presentation", "document text", "document web", "document email", "comment",
    "list box", "grouping", "image map", "notification", "info bar", "level bar", "title bar", "block quote",
    "audio", "video", "definition", "article", "landmark", "log", "marquee", "math", "rating", "timer", "static",
    "math fraction", "math root", "subscript", "superscript", "description list", "description term", "description value",
    "footnote", "content deletion", "content insertion", "mark", "suggestion", "push button menu",
];

/// The name of role number `n`; `unknown` past the table.
pub fn name(n: u32) -> &'static str {
    NAMES.get(n as usize).copied().unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_name_roles_as_at_spi_does() {
        assert_eq!(name(0), "invalid");
        assert_eq!(name(23), "frame");
        assert_eq!(name(32), "list item");
        assert_eq!(name(43), "button");
        assert_eq!(name(79), "entry");
        assert_eq!(name(129), "push button menu");
        assert_eq!(name(500), "unknown");
    }
}
