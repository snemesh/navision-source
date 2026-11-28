// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-keyring-prompter`: NovaOS's own system prompter for gnome-keyring.
//! When a program reads a secret from a locked keyring, gnome-keyring asks
//! `org.gnome.keyring.SystemPrompter` for the password; this answers it with
//! NovaOS's password window instead of gcr-prompter (docs/adr/0002-keyring-login.md).
//!
//! D-Bus starts it on the first prompt (scripts/nova-portals puts its
//! activation file before gcr's) and it goes away when nothing has been asked
//! for [`IDLE`]. Started before the desktop has a screen, it keeps the prompt
//! until the screen is there ([`display`]) — in the user's own runtime
//! folder; on a test bus with none it refuses at once; a refused or failed prompt costs
//! nothing, and the next request shows the window again.

mod dialog;
mod display;

use dialog::PromptDialog;
use nova_keyring::prompter::bus::{Service, StartError};
use nova_polkit::{
    driver,
    prompt::{tty::Tty, Prompt},
};
use nova_polkit_agent::window::{
    app::AuthWindow,
    mailbox::{Mailbox, WindowPrompt},
    ui, APP_ID,
};
use std::{process::ExitCode, sync::Arc, time::Duration};

const USAGE: &str = "nova-keyring-prompter [--tty]
  --tty   ask on this terminal instead of in a window (tests, no desktop)";

/// How long the prompter stays with nothing to ask. Why: programs read their
/// secrets in bursts (Chrome, gh and the dictation key right after login, a
/// retry right after a wrong password), and a running prompter answers them
/// without a new start; past that it is a process for nothing. What it cuts:
/// only the idle process — the name is given back first, and the next
/// prompt starts a new one through D-Bus. Load does not matter: a prompt in
/// progress keeps it alive however long the user takes.
const IDLE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    // Never with a library preloaded into it: the password is typed here.
    nova_envguard::guard("nova-keyring-prompter");
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tty = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--tty"] => true,
        ["-h" | "--help"] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("usage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(tty) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(tty: bool) -> Result<(), String> {
    let conn = zbus::blocking::Connection::session().map_err(|e| format!("session bus: {e}"))?;
    let mailbox = Arc::new(Mailbox::default());
    let (answers, inputs) = driver::channel();
    let prompt: Box<dyn Prompt> = if tty { Box::new(Tty::new()) } else { Box::new(WindowPrompt(mailbox.clone())) };
    let user = std::env::var("USER").unwrap_or_default();
    let service = match Service::start(conn, Box::new(PromptDialog::new(prompt, answers, user))) {
        Ok(s) => s,
        // Another prompter serves the session: nothing for this one to do.
        Err(StartError::Taken) => {
            tracing::info!("another keyring prompter serves the session; this one steps aside");
            return Ok(());
        }
        Err(e) => return Err(e.to_string()),
    };
    tracing::info!("keyring prompter ready");
    {
        let service = service.clone();
        std::thread::Builder::new().name("answers".into()).spawn(move || dialog::bridge(inputs, service)).map_err(|e| e.to_string())?;
    }
    let idle = move || {
        while !service.wait_idle(IDLE) {}
        tracing::info!("keyring prompter: nothing asked for a while; leaving");
        // The window loop may sleep waiting for a screen: the process ends here.
        std::process::exit(0);
    };
    if tty {
        idle();
    }
    std::thread::Builder::new().name("idle".into()).spawn(idle).map_err(|e| e.to_string())?;
    serve(&mailbox);
    Ok(())
}

/// The window for every prompt, once the desktop has a screen for it.
fn serve(mailbox: &Arc<Mailbox>) {
    while let Some((view, answers)) = mailbox.next_request() {
        let name = display::name();
        match display::socket(&name) {
            Some(s) if !s.exists() && !display::may_come(&s) => {
                tracing::info!(socket = %s.display(), "keyring prompter: no screen here and none will come; the prompt is refused");
                answers.cancel();
                continue;
            }
            Some(s) => {
                if let Err(e) = display::wait(&s) {
                    tracing::warn!(%e, "keyring prompter: cannot watch for the desktop's socket; trying it as it is");
                }
            }
            None => tracing::warn!("keyring prompter: no XDG_RUNTIME_DIR; trying the display as it is"),
        }
        // SAFETY: set before the window's thread reads it, on the thread
        // that runs the window; nothing else reads the environment here.
        unsafe { std::env::set_var("WAYLAND_DISPLAY", &name) };
        let size = ui::size(&view);
        let config = nova_app::Config { app_id: APP_ID, single_instance: false, min_size: size, default_size: size, maximized: false, fixed: true, parent: None, strip: None };
        let fallback = answers.clone();
        let mb = mailbox.clone();
        let code = nova_app::run(config, Vec::new(), move |waker, _| Box::new(AuthWindow::new(view, answers, mb, waker)));
        mailbox.set_waker(None);
        if code != 0 {
            tracing::warn!(code, "keyring prompter: the window could not be shown; the prompt is cancelled");
        }
        // No window, or the desktop went away under it: the prompt is
        // cancelled. One already answered ignores this.
        fallback.cancel();
    }
}
