// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-launch-tee LOG -- PROGRAM [ARGS…]`: start an installed program
//! with its output read for the launch card (`nova_launch::tee`). The
//! compositor puts it before the programs it starts from «Программы» and
//! the command bar; its stdout is the compositor's pipe.

use std::process::ExitCode;

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("nova-launch-tee: only for NovaOS on Linux");
    ExitCode::from(2)
}

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use std::{ffi::OsString, path::PathBuf};
    nova_panic::install_default();
    const USAGE: &str = "usage: nova-launch-tee LOG -- PROGRAM [ARGS…]";
    let mut args = std::env::args_os().skip(1);
    let (Some(log), Some(dash)) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if dash != "--" {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let argv: Vec<OsString> = args.collect();
    let code = nova_launch::tee::run(&PathBuf::from(log), &argv);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
