// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-files`: NovaOS's file manager ("Файлы") as a Wayland client of its
//! own, so a crash or a stuck file operation never takes the desktop down.
//!
//! The model is `nova-files`; the window body is `ui`, drawn with the
//! compositor's renderer through `nova-app`, under the compositor's frame.
//! One window per desktop: the dock's button and a second launch bring the
//! running one forward. `--pick` makes it another app's file chooser: the
//! request comes on stdin, the answer goes to stdout (`nova-pick`), and the
//! window is a dialog of the asking app's window. `--look` is Quick Look's
//! own window, which a Files window starts and tells what to show (`look`).

mod field;
mod look;
mod open;
#[cfg(test)]
mod prints;
mod ui;
mod window;

use std::process::ExitCode;

const USAGE: &str = "nova-files [--view icons|list|cols|dual[,max]] [--folder PATH | PATH | file://…]
  a folder is shown; a file is shown selected in its folder
nova-files --pick   pick for another app: a nova-pick request on stdin, the answer on stdout
nova-files --look   Quick Look's own window: the paths to show on stdin, one a line";

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
    // A folder's name need not be UTF-8: such a one comes as its address.
    let args = open::args(std::env::args_os().skip(1), &cwd);
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--pick") {
        return pick(args);
    }
    if args.iter().any(|a| a == "--look") {
        return look::run(args);
    }
    let (view, maximized) = window::view_of(&args);
    let folder = window::folder_of(&args);
    let config = nova_app::Config {
        app_id: "nova-files",
        single_instance: true,
        // The body runs under the title strip: the frame keeps its size.
        min_size: (400, 344),
        default_size: (1018, 648),
        maximized,
        fixed: false,
        parent: None,
        strip: Some(ui::STRIP),
    };
    let code = nova_app::run(config, args, |waker, _| {
        let home = nova_paths::xdg::home();
        let mut w = window::FilesWindow::new(&home, waker);
        w.look_apart();
        if let Some(path) = &folder {
            w.show(path);
        }
        if let Some(view) = view {
            w.set_view(view);
        }
        Box::new(w)
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}

/// The window as another app's file chooser, for the request on stdin.
fn pick(args: Vec<String>) -> ExitCode {
    let pick = match nova_pick::Pick::read(std::io::stdin().lock()) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("nova-files --pick: no request on stdin: {err}");
            return ExitCode::from(2);
        }
    };
    let config = nova_app::Config {
        app_id: "nova-files",
        // Every request is a window of its own, over its own app.
        single_instance: false,
        min_size: (560, 380),
        default_size: (880, 560),
        maximized: false,
        fixed: false,
        parent: pick.parent.clone(),
        strip: None,
    };
    let code = nova_app::run(config, args, |waker, _| {
        let home = nova_paths::xdg::home();
        Box::new(window::FilesWindow::picking(&home, waker, &pick, Box::new(std::io::stdout())))
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}
