// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.kde.StatusNotifierItem` object: the icon's properties from the
//! shared state, its methods printed.

use crate::{say, Shared, MENU_PATH};
use serde_json::json;
use zbus::{object_server::SignalEmitter, zvariant::OwnedObjectPath};

/// SNI's `a(iiay)`.
type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

/// A solid opaque picture in each of the sizes, ARGB in network order.
fn solid([r, g, b]: [u8; 3]) -> Pixmaps {
    [22, 44].into_iter().map(|side| (side, side, [255, r, g, b].repeat((side * side) as usize))).collect()
}

pub struct Item {
    state: Shared,
}

impl Item {
    pub fn new(state: Shared) -> Self {
        Self { state }
    }

    fn with<T>(&self, f: impl FnOnce(&crate::State) -> T) -> T {
        f(&self.state.lock().unwrap())
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".into()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        self.with(|s| s.id.clone())
    }

    #[zbus(property)]
    fn title(&self) -> String {
        self.with(|s| s.title.clone())
    }

    #[zbus(property)]
    fn status(&self) -> String {
        self.with(|s| s.status.clone())
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        self.with(|s| s.icon_name.clone())
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        self.with(|s| if s.icon_name.is_empty() { solid(s.colour) } else { Vec::new() })
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Pixmaps {
        solid([0xFF, 0x3B, 0x30])
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        self.with(|s| (String::new(), Vec::new(), s.title.clone(), s.tooltip.clone()))
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        self.with(|s| s.item_is_menu)
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        let path = if self.with(|s| s.has_menu) { MENU_PATH } else { "/" };
        OwnedObjectPath::try_from(path).expect("a valid path")
    }

    fn activate(&self, x: i32, y: i32) {
        say(json!({ "event": "activate", "x": x, "y": y }));
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        say(json!({ "event": "secondary_activate", "x": x, "y": y }));
    }

    fn scroll(&self, delta: i32, orientation: String) {
        say(json!({ "event": "scroll", "delta": delta, "orientation": orientation }));
    }

    fn context_menu(&self, x: i32, y: i32) {
        say(json!({ "event": "context_menu", "x": x, "y": y }));
    }

    // Emitted from the command reader through the connection; declared for introspection.
    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_attention_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_overlay_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_icon_theme_path(emitter: &SignalEmitter<'_>, path: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn new_menu(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}
