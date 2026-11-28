// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-sudo`: sudo for agents. Each command goes to `nova-rootd`, which
//! asks the user in NovaOS's dialog showing the command whole, and runs it
//! as root with this program's stdin, stdout and stderr; the exit code is
//! the command's. Called `sudo` (the link [`nova_root::shim_dir`] makes)
//! it is the same program. The password never passes through here.

use nova_root::{
    args::{self, Plan},
    client::{self, Refused, Request},
};
use std::{io::Write, os::fd::AsFd};

fn main() {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args::plan(&args, nova_root::full::on()) {
        Plan::Done { text, code } => {
            print!("{text}");
            code
        }
        Plan::Fail(why) => fail(&why, 1),
        Plan::Run { env, argv, dir } => run(&env, &argv, dir.as_deref()),
    };
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}

fn run(env: &[String], argv: &[String], dir: Option<&str>) -> i32 {
    let keep: Vec<String> = std::env::vars().filter(|(name, _)| nova_root::kept(name)).map(|(n, v)| format!("{n}={v}")).collect();
    let here = std::env::current_dir().unwrap_or_else(|_| "/".into());
    // `-D`: relative to the caller's folder, as sudo takes it.
    let cwd = dir.map_or_else(|| here.clone(), |d| here.join(d));
    let stdio = [std::io::stdin().as_fd(), std::io::stdout().as_fd(), std::io::stderr().as_fd()].map(|fd| fd.try_clone_to_owned());
    let [Ok(stdin), Ok(stdout), Ok(stderr)] = stdio else {
        return fail("нет stdin, stdout или stderr", 1);
    };
    let conn = match client::connect() {
        Ok(conn) => conn,
        Err(err) => return fail(&format!("нет системной шины: {err}"), 1),
    };
    match client::run(&conn, &Request { argv, env, keep: &keep, cwd: &cwd }, [stdin, stdout, stderr]) {
        Ok(code) => code,
        Err(Refused::NotAllowed) => fail(&Refused::NotAllowed.to_string(), 1),
        Err(why) => fail(&why.to_string(), 1),
    }
}

fn fail(why: &str, code: i32) -> i32 {
    eprintln!("nova-sudo: {why}");
    code
}
