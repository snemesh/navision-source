// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-portal`: NovaOS's backend for xdg-desktop-portal. Its file chooser
//! (`org.freedesktop.impl.portal.FileChooser`) is a NovaOS Files window in
//! picker mode, a dialog over the asking app's window: Chrome, Claude
//! Desktop and every app that opens and saves files through the portal get
//! NovaOS's picker instead of GTK's.
//!
//! It is also the desktop's file manager on the bus,
//! `org.freedesktop.FileManager1` ([`manager`]): "Show in folder" in Chrome
//! and other apps opens Files there, with the file selected.
//!
//! D-Bus starts it on the first call to either name (`scripts/nova-portals`
//! installs its service and `.portal` files) and it goes once no request
//! has been in flight for a while. Each request is a `nova-files --pick`
//! process of its own ([`picker`]); the call's words are [`options`]'.

mod chooser;
mod idle;
mod manager;
mod mime;
mod options;
mod picker;

use std::{process::ExitCode, sync::Arc, time::Duration};

/// The bus name of the backend, and its object.
const NAME: &str = "org.freedesktop.impl.portal.desktop.nova";
const PATH: &str = "/org/freedesktop/portal/desktop";
/// How long it stays without requests.
const IDLE: Duration = Duration::from_secs(10);

const USAGE: &str = "nova-portal [--idle SECONDS] [--any-caller]
  --idle SECONDS  go after this long without requests (default 10)
  --any-caller    take calls from anyone, not only xdg-desktop-portal (check scripts)";

#[derive(Debug, PartialEq)]
struct Options {
    idle: Duration,
    any_caller: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options { idle: IDLE, any_caller: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--idle" => o.idle = Duration::from_secs_f64(it.next().and_then(|s| s.parse().ok()).filter(|s: &f64| *s >= 0.0).ok_or("--idle needs seconds")?),
            "--any-caller" => o.any_caller = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let opts = match parse(&args) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("{err}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn run(opts: Options) -> Result<(), String> {
    let idle = Arc::new(idle::Idle::default());
    let chooser = chooser::Chooser { picker: Arc::new(picker::FilesPicker::beside_me()), idle: idle.clone(), any_caller: opts.any_caller };
    let files = manager::FilesShower { program: nova_launch::sibling("nova-files") };
    let manager = manager::FileManager { shower: Arc::new(files), idle: idle.clone() };
    let conn = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(PATH, chooser))
        .and_then(|b| b.serve_at(manager::PATH, manager))
        .and_then(|b| b.build())
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    // Each name on its own: another file manager may hold FileManager1, or
    // an earlier nova-portal the chooser's name, and the other still serves.
    let names: Vec<&str> = [NAME, manager::NAME]
        .into_iter()
        .filter(|name| match conn.request_name(*name) {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(name, "cannot take the name: {err}");
                false
            }
        })
        .collect();
    if names.is_empty() {
        return Err("both names are taken".into());
    }
    tracing::info!(?names, "the NovaOS file chooser and file manager are ready");
    // The call that started it arrives within the first idle time.
    idle.wait(opts.idle);
    tracing::info!("no requests for {:?}; going", opts.idle);
    for name in names {
        let _ = conn.release_name(name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        assert_eq!(parse(&[]), Ok(Options { idle: IDLE, any_caller: false }));
        let args: Vec<String> = ["--idle", "1.5", "--any-caller"].iter().map(|s| s.to_string()).collect();
        assert_eq!(parse(&args), Ok(Options { idle: Duration::from_millis(1500), any_caller: true }));
        assert!(parse(&["--idle".into()]).is_err() && parse(&["--x".into()]).is_err());
    }
}
