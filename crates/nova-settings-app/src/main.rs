// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-settings`: Navision's Settings as a Wayland client of its own. The
//! compositor keeps every setting and what each section shows; this app
//! asks for the open section's model over the control socket, draws it
//! with the shell's own Settings code (`nova-shell-ui`) and sends what a
//! control does back. One window per desktop: a second launch names the
//! section to show (`nova-settings wifi`).

mod fonts;
mod dispatcher;
mod phone;
mod keys;
mod link;
mod nav;
#[cfg(test)]
mod prints;
mod turn;
mod window;

use nova_ipc::SectionId;
use nova_shell_ui::settings;
use std::process::ExitCode;

/// The title strip the app draws in: the sidebar's title and the
/// section's header share it with the frame's controls, as in the panel
/// (`set::TITLEBAR` of `nova-shell-ui`'s Settings).
pub(crate) const TITLE_STRIP: u32 = 52;

const USAGE: &str = "nova-settings [--assistant] [SECTION]
  SECTION: appearance, wallpaper, dock, desktop, wifi, bluetooth, keyboard, shortcuts, voice, speech,
  screenshots, monitors, terminal, sounds, accounts, report, focus, power;
  agents, roles, limits, behavior, security, summary, assistant_look (and the old assistant) open the
  Помощник's own window
  --assistant: the Помощник's own window of settings (agents, roles, limits, behavior, security, speech)";

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // The Помощник's own window: a window of its own beside Settings. A key
    // of its sections opens it too (`nova-settings roles`, the old
    // `assistant`): Settings have no page of the Помощник.
    let named = args.iter().find_map(|a| SectionId::by_key(a));
    let assistant = args.iter().any(|a| a == "--assistant") || named.is_some_and(|s| settings::window_of(s) == settings::Window::Assistant);
    let first = if assistant { SectionId::Agents } else { SectionId::Appearance };
    let section = named.map_or(first, settings::shown_for);
    let config = nova_app::Config {
        app_id: if assistant { window::ASSISTANT_APP_ID } else { window::APP_ID },
        single_instance: true,
        // The panel's window at 1920×1080 (52vw × 64vh); its height is the
        // least that holds Клавиатура, the tallest section, whole.
        // As short as a title band and a few rows: on a small screen the
        // compositor makes the window fit between the top bar and the
        // dock, and the page and the sidebar scroll.
        min_size: (760, 420),
        // The Помощник's own is wider: «Роли» has four choices a row.
        default_size: if assistant { (1180, 760) } else { (998, 710) },
        maximized: false,
        fixed: false,
        parent: None,
        strip: Some(TITLE_STRIP),
    };
    let code = nova_app::run(config, args, move |waker, _| {
        let link: Box<dyn link::Link> = match link::Socket::connect(waker.clone()) {
            Ok(socket) => Box::new(socket),
            Err(err) => {
                tracing::warn!(%err, "settings: no control socket");
                Box::new(link::Down)
            }
        };
        let user = std::env::var("USER").unwrap_or_default();
        let window = if assistant { window::SettingsWindow::assistant(link, section) }
            else { window::SettingsWindow::new(link, section).for_user(user) };
        Box::new(window.with_dispatcher(waker.clone()).with_phone(waker))
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}
