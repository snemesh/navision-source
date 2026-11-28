// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-monitor`: NovaOS's system monitor («Мониторинг») as a Wayland
//! client of its own. The dock opens it on a desktop of its own.
//!
//! The readings are `nova-monitor`'s (`/proc`, `/sys`, `journalctl`, all
//! without root), taken on a worker thread once a second, and only while
//! the window is drawn: on a desktop not shown the compositor sends it no
//! frame callbacks, so it draws nothing and asks for nothing. `feed` keeps
//! the minute of history the charts show, `sampling` the workers, `acts`
//! what a click does to a program (restart, end, ask Помощник), `ui` the
//! body, `window` the toolkit's events.

mod acts;
mod fake;
mod feed;
#[cfg(test)]
mod prints;
mod sampling;
mod ui;
mod widgets;
mod window;
mod words;

use std::process::ExitCode;

const USAGE: &str = "nova-monitor [--processes | --overview]   the window, on «Процессы» or «Обзор»
nova-monitor --widgets [--gallery]         the desktop's widgets (the gallery to add them)
NOVA_MONITOR_FAKE=1: readings of its own, taken once (check scripts)";

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--widgets") {
        return widgets(args);
    }
    let config = nova_app::Config {
        app_id: "nova-monitor",
        single_instance: true,
        min_size: (900, 620),
        default_size: (1440, 900),
        maximized: true,
        fixed: false,
        parent: None,
        strip: None,
    };
    let code = nova_app::run(config, args, |waker, args| {
        let mut w = if fake::on() { window::MonitorWindow::fake(waker) } else { window::MonitorWindow::new(waker) };
        w.open_with(args);
        Box::new(w)
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}

/// The widgets' surface; none on the desktop and no gallery asked for: nothing to show.
fn widgets(args: Vec<String>) -> ExitCode {
    let layout = widgets::layout::Layout::load();
    if layout.widgets.is_empty() && !args.iter().any(|a| a == "--gallery") {
        return ExitCode::SUCCESS;
    }
    let config = nova_app::Config {
        app_id: "nova-monitor-widgets",
        single_instance: true,
        min_size: (1, 1),
        default_size: (1920, 1080),
        maximized: false,
        fixed: false,
        parent: None,
        strip: None,
    };
    let layer = nova_app::Layer { namespace: "nova-widgets" };
    let code = nova_app::run_layer(config, layer, args, |waker, args| Box::new(widgets::Widgets::new(waker, layout, args)));
    ExitCode::from(code.clamp(0, 255) as u8)
}
