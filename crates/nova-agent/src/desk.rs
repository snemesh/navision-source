// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's NovaOS tools: what `nova-system` serves it under the
//! server name `nova` and nova-agentd lets it use without asking. One list
//! for both, so the server and the permissions never drift apart.
//!
//! The dispatcher is the voice: the user talks and does not touch the
//! keyboard or the mouse then. So besides the machine's summaries it has
//! the user's desktop as the user sees it — eyes (a screenshot, the text on
//! it), windows, starting programs, folders and pages, the elements of a
//! window and the hands — for a look or a short action. Everything else of
//! `nova-mcp` (tests, recordings, Settings, installing and removing, a
//! restart) stays the tasks', as does any long work.

/// The MCP server's name for the agent: its tools are `mcp__nova__…`, the
/// names the full `nova-mcp` of every task has too.
pub const SERVER: &str = "nova";

/// The machine's summaries: they only read.
pub const SUMMARIES: [&str; 2] = ["system_status", "projects"];

/// The user's desktop: eyes, windows, programs, a window's elements, hands.
pub const DESK: [&str; 18] = [
    "screenshot",
    "read_text",
    "windows",
    "focus_window",
    "move_window",
    "close_window",
    "launch_app",
    "run",
    "open_folder",
    "browser_open",
    "ui_find",
    "ui_tree",
    "ui_act",
    "click",
    "type_text",
    "press_keys",
    "scroll",
    "wait_settled",
];

/// Every tool of the dispatcher's `nova`.
pub fn tools() -> impl Iterator<Item = &'static str> {
    SUMMARIES.into_iter().chain(DESK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summaries_and_the_desk_are_one_list_without_repeats() {
        let mut names: Vec<&str> = tools().collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        assert_eq!(count, SUMMARIES.len() + DESK.len());
        for kept_for_tasks in ["test_start", "record_start", "remove_app", "restart_novaos", "set_system", "desk_use", "free_space"] {
            assert!(!names.contains(&kept_for_tasks), "{kept_for_tasks}");
        }
    }
}
