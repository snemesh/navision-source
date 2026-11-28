// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-programs`: NovaOS's «Программы» as a Wayland client of its own.
//! The compositor reads the installed programs, keeps the user's choice of
//! hidden ones and removes packages; this app lists them as icons with
//! the shell's own drawing (`nova-shell-ui`), starts the one pressed and
//! asks for the rest over the control socket. One window per desktop.

mod icons;
#[cfg(test)]
mod prints;
mod wave;
mod window;

use std::process::ExitCode;

/// The window's title band: the app draws «Программы» in it, as the panel did.
pub(crate) const TITLE_STRIP: u32 = 56;

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let config = nova_app::Config {
        app_id: "nova-programs",
        single_instance: true,
        // The compositor sizes the window to its rows (the panel's place).
        min_size: (200, 200),
        default_size: (1232, 600),
        maximized: false,
        fixed: false,
        parent: None,
        strip: Some(TITLE_STRIP),
    };
    let code = nova_app::run(config, Vec::new(), move |waker, _| Box::new(window::ProgramsWindow::new(waker)));
    ExitCode::from(code.clamp(0, 255) as u8)
}
