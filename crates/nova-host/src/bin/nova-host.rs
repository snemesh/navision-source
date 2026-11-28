// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-host`: an agent's `systemctl`, `systemd-run` and `busctl` (links
//! by those names in the folder first in its `PATH`, `nova_host::TOOLS`).
//! System scope runs the real tool right here; the user's (`--user`) goes
//! to nova-agentd outside the cage, which runs a command that only looks at
//! once and asks the user for anything else (`nova_host`). Exits with the
//! command's code; refused, with 1. `nova-host TOOL ARGS…` is the same as
//! calling it TOOL.

use nova_host::client::{self, Outcome};
use std::{os::fd::AsFd, os::unix::process::CommandExt, path::Path};

fn main() {
    nova_panic::install_default();
    let mut args = std::env::args_os();
    let me = args.next().map(|a| Path::new(&a).file_name().unwrap_or_default().to_string_lossy().into_owned()).unwrap_or_default();
    let mut args: Vec<String> = match args.map(|a| a.into_string()).collect() {
        Ok(args) => args,
        Err(_) => fail(&me, "аргументы должны быть текстом"),
    };
    let tool = if me == nova_host::CLIENT {
        if args.is_empty() {
            fail(&me, "usage: nova-host TOOL ARGS…");
        }
        args.remove(0)
    } else {
        me
    };
    let Some(real) = nova_host::real(&tool) else { fail(&tool, &format!("nova-host stands in only for {}", nova_host::ways_out())) };
    let socket = std::env::var_os(nova_host::SOCKET_VAR).filter(|s| !s.is_empty());
    let Some(socket) = socket.filter(|_| nova_host::leaves(&tool, &args)) else {
        // Not caged, or the system's scope: the real one, as if called.
        let err = std::process::Command::new(real).arg0(&tool).args(&args).exec();
        fail(&tool, &format!("{real}: {err}"));
    };
    let ask = nova_host::wire::Ask { tool: tool.clone(), argv: args, cwd: std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default() };
    let (stdin, stdout, stderr) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let stdio = [stdin.as_fd(), stdout.as_fd(), stderr.as_fd()];
    let asking = |line: &str| eprintln!("{tool}: команда выполнится вне песочницы — ждёт разрешения пользователя в «Помощнике»: {line}");
    match client::run(Path::new(&socket), &ask, stdio, asking) {
        Ok(Outcome::Ran(code)) => std::process::exit(code),
        Ok(Outcome::Refused(why)) => fail(&tool, &why),
        Err(err) => fail(&tool, &format!("nova-agentd не отвечает ({err})")),
    }
}

fn fail(tool: &str, why: &str) -> ! {
    eprintln!("{tool}: {why}");
    std::process::exit(1)
}
