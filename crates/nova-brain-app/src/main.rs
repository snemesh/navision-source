// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-brain`: NovaOS's Помощник window (System Brain's chat) as a
//! Wayland client of its own, so a panic in the chat or a service that
//! hangs never takes the desktop down.
//!
//! The model is `nova-brain` (sessions, transcript, draft; the requests to
//! `nova-agentd` run on its worker thread, which wakes this process's
//! event loop when answers or streamed entries arrive); the window body is
//! `ui`, drawn with the compositor's renderer through `nova-app`, under the
//! compositor's frame; selecting and copying the transcript is `select`,
//! the pointer and the arrows over the draft `draft`, thumbnails of
//! attached pictures `thumbs`. Answers are drawn from their Markdown
//! (`ui::md`); highlighted code and SVG pictures are made on workers
//! (`lazy`, `svg`); links and previews open through `open`. One window per
//! desktop: the dock's button and the
//! compositor's `ask` request (Files' «Спросить») start `nova-brain`, and a
//! second launch hands its arguments to the running window.

mod choose;
pub mod dispatcher_settings;
mod draft;
mod lazy;
mod open;
#[cfg(test)]
mod prints;
mod select;
mod svg;
mod thumbs;
mod ui;
mod window;
mod words;

use std::process::ExitCode;

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", window::USAGE);
        return ExitCode::SUCCESS;
    }
    let launch = match window::Launch::parse(&args) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let config = nova_app::Config {
        app_id: "nova-brain",
        // «Открыть рядом»'s second window is a window of its own.
        single_instance: !launch.beside,
        min_size: (420, 320),
        default_size: (1040, 680),
        maximized: false,
        fixed: false,
        parent: None,
        // The title row is the title bar, as Claude Code's (`ui::title`).
        strip: Some(ui::STRIP),
    };
    let code = nova_app::run(config, args, |waker, _| {
        let wake = waker.clone();
        let mut w = window::BrainWindow::new(nova_brain::socket_path(), nova_app::look::settings_path(), waker, &launch);
        w.keep_sidebar_width();
        // The user's projects, for the groups until the service lists them (a test never reads them, #1059).
        w.app.projects.read_user(&wake);
        // The groups' order and the hidden ones, from the user's state.
        w.app.keep_arrange(Box::new(nova_brain::tree::arrange::store::FileStore::of_user()));
        // The CLIs' sessions put away, from the user's state; this computer's folders and apps.
        let shelf = nova_brain::shelf::store::FileStore::of_user();
        w.app.keep_shelf(Box::new(shelf), std::sync::Arc::new(nova_brain::shelf::hands::Local));
        // The cloud sessions started here, from the user's state.
        w.app.keep_clouds(nova_brain::cloud::store::Store::of_user());
        // Whether the subscription is signed in, before the first message.
        w.app.recheck_sign_in();
        // «Разговор» on when the window before it went comes back; a window
        // beside the first neither keeps nor resumes it.
        if !launch.beside {
            w.app.keep_talk(Box::new(nova_brain::talk::keep::FileStore::of_desktop(wake.clone())));
        }
        // What «Настроить» installs from somebody else, a model reads too, and
        // what is let through goes into the user's ledger (`kit::gate`).
        w.app.projects.kit.gate.for_the_user();
        Box::new(w)
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}
