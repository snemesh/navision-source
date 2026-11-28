// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-editor`: NovaOS's text editor («Редактор») as a Wayland client of
//! its own, so a crash in it never takes the desktop down. Text files open
//! here from Files, from Помощник's answers and from `xdg-open`
//! (`nova_launch::open` decides), and the dock's «Редактор» starts it.
//!
//! A document is `doc`: its text in `nova_text::Buffer` (a rope, undo by
//! edits, and the selection and keys every NovaOS text field has); its
//! rows on screen are `wrap` (laid out again only where an edit touched
//! them; a big text whole on a worker, `layout`), its scroll and
//! highlighter runs `view`. Files are read and saved
//! on a worker thread that exists only while there is work (`nova_app::worker`,
//! `disk`); code is highlighted by tree-sitter on another (`hl`, with
//! `nova-syntax`: a big file keeps its tree and only the lines on screen
//! are coloured) and formatted on a third (`format`, with `nova-format`);
//! «Открыть…» and «Сохранить как…» ask NovaOS's file chooser (`chooser`).
//! The window body is `ui`, its input `window`; the editing an editor of
//! code adds to a field is `edit`, the find bar `find`; text not saved yet
//! is kept for the next editor if this one ends without asking
//! (`recover`). One window per
//! desktop: a second launch opens its files in the running window's tabs.

#[cfg(test)]
mod bench;
mod chooser;
mod disk;
mod doc;
mod edit;
mod find;
mod format;
mod hl;
mod launch;
mod layout;
#[cfg(test)]
mod prints;
mod recover;
mod ui;
mod view;
mod watch;
mod window;
mod wrap;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    // A file's name need not be UTF-8: such a one comes as its address.
    let args = nova_paths::uri::text_args(std::env::args_os().skip(1), &cwd);
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", launch::USAGE);
        return ExitCode::SUCCESS;
    }
    // Whole paths: a running window (another folder) may take them.
    let args = launch::absolute(&args, &cwd);
    let config = nova_app::Config {
        app_id: "nova-editor",
        single_instance: true,
        min_size: (420, 300),
        default_size: (960, 680),
        maximized: false,
        fixed: false,
        parent: None,
        strip: None,
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or(cwd);
    let code = nova_app::run(config, args, move |waker, args| {
        let opens = launch::parse(args, |p| p.exists());
        let window = window::EditorWindow::new(waker, opens, Arc::new(nova_pick::Files::beside_me()), home);
        // What an editor that ended without asking never saved opens again;
        // without a folder to keep texts in, the editor works as before.
        let root = recover::root();
        Box::new(match recover::Store::open(&root) {
            Ok(store) => {
                let found = store.adopt(&root);
                window.keeping(store, found)
            }
            Err(err) => {
                tracing::warn!(%err, root = %root.display(), "no folder for texts not saved yet: they are not kept");
                window
            }
        })
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}
