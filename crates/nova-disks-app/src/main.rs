// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-disks`: NovaOS's disk utility («Диски») as a Wayland client of its
//! own, so a stuck disk operation or a crash never takes the desktop down.
//!
//! The model is `nova-disks` (udisks2 on the system bus, or the fake
//! server with `NOVA_DISKS_FAKE=1`); it reads and runs operations on its
//! own threads and wakes this window's loop. The window body is `ui`, drawn
//! with the compositor's renderer through `nova-app`; `model` reads the
//! snapshot for it, `sheet` is the sheets' state machine, `session` the link
//! to the service, `motion` the springs. One window per desktop.

mod alias;
mod files;
mod image_words;
mod model;
mod motion;
#[cfg(test)]
mod prints;
mod session;
mod sheet;
mod speed;
mod toast;
mod ui;
mod window;
mod words;

use std::process::ExitCode;

const USAGE: &str = "nova-disks  (NOVA_DISKS_FAKE=1: the development server's disks in memory)";

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let config = nova_app::Config {
        app_id: "nova-disks",
        single_instance: true,
        min_size: (760, 520),
        default_size: (1140, 678),
        maximized: false,
        fixed: false,
        parent: None,
        strip: None,
    };
    let code = nova_app::run(config, args, |waker, _| {
        let wake = move || waker();
        Box::new(window::DisksWindow::new(nova_disks::open(), wake))
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}
