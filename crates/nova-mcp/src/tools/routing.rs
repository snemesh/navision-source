// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which tools operate GUI state: absent an explicit user choice, their first
//! connection opens the configured testing desktop. Settings and machine reads
//! keep working without creating a GUI. This policy is shared by every launcher.

pub fn testing(name: &str) -> bool {
    matches!(name,
        "windows" | "outputs" | "focus_window" | "close_window" | "set_window_frame"
        | "maximize_window" | "minimize_window" | "fullscreen_window" | "toggle_tiling"
        | "set_layout" | "swap_master" | "switch_desktop" | "move_window" | "run"
        | "tray" | "tray_action" | "launch_app" | "open_folder" | "open_settings" | "open_markup"
        | "ui_tree" | "ui_find" | "ui_focused" | "ui_act"
        | "pointer_move" | "click" | "drag" | "scroll" | "swipe" | "type_text"
        | "press_keys" | "wait_settled" | "pointer_position" | "screenshot" | "read_text"
        | "browser_open" | "browser_go" | "browser_read" | "browser_click" | "browser_fill"
        | "browser_close" | "web_console" | "web_network" | "web_page" | "record_start")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;

    #[test]
    fn every_window_launch_and_focus_path_selects_the_testing_desktop() {
        for name in ["desk_open", "test_start"] { assert!(!testing(name), "{name} has its own switch gate"); }
        for set in [Box::new(tools::desktop::Desktop) as tools::Set, Box::new(tools::layout::Layout)] {
            for tool in set.tools() {
                let name = tool["name"].as_str().unwrap();
                assert!(testing(name), "unrouted GUI tool: {name}");
            }
        }
        for name in ["browser_open", "browser_go", "launch_app", "record_start", "open_settings", "ui_act", "screenshot", "tray_action"] {
            assert!(testing(name), "{name}");
        }
        for name in ["settings", "set_system", "change_setting", "system_status", "desk_use", "desk_status"] {
            assert!(!testing(name), "{name} must not create a test environment");
        }
    }
}
