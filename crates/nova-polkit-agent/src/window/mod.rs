// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog as NovaOS windows: one window per request, opened
//! on the main thread when the agent asks ([`mailbox`]) and gone when the
//! request is over. Between requests the process holds no Wayland
//! connection at all, so a restart of the compositor costs it nothing: the
//! next window connects to the same socket again.
//!
//! The window is an ordinary `nova-app` toplevel of one size ([`ui::size`]),
//! focused and centred by the compositor; [`app`] handles its input,
//! [`field`] the password's editing and [`command`] the box of a root
//! request's command.

pub mod app;
pub mod command;
pub mod field;
pub mod mailbox;
pub mod ui;

use app::AuthWindow;
use mailbox::Mailbox;
use std::sync::Arc;

/// The window's xdg app id.
pub const APP_ID: &str = "nova-polkit-agent";

/// Shows a window for every request until the agent stops.
pub fn serve(mailbox: Arc<Mailbox>) {
    while let Some((view, answers)) = mailbox.next_request() {
        let size = ui::size(&view);
        let config = nova_app::Config { app_id: APP_ID, single_instance: false, min_size: size, default_size: size, maximized: false, fixed: true, parent: None, strip: None };
        let fallback = answers.clone();
        let mb = mailbox.clone();
        let code = nova_app::run(config, Vec::new(), move |waker, _| Box::new(AuthWindow::new(view, answers, mb, waker)));
        mailbox.set_waker(None);
        if code != 0 {
            tracing::warn!(code, "the password window could not be shown; the request is cancelled");
        }
        // No window (no desktop), or the desktop went away under it: the
        // request is cancelled. One already over ignores this.
        fallback.cancel();
    }
}
