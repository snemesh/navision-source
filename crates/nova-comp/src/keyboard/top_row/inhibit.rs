// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! logind held off the sleep key: `systemd-inhibit` with a block lock on
//! `handle-suspend-key`, running `cat` on a pipe of ours. The lock lasts as
//! long as that process; it goes when the hold is let go, and with NovaOS
//! (the parent-death signal of [`nova_child::Service`]). polkit grants it to
//! the active session without asking.

use nova_child::{Program, Service};

#[derive(Default)]
pub struct SleepKeyHold {
    holder: Option<Service>,
}

fn program() -> Program {
    let args = ["--what=handle-suspend-key", "--who=NovaOS", "--why=F6 — «Не беспокоить», как в macOS", "--mode=block", "cat"];
    args.into_iter().fold(Program { path: "systemd-inhibit".into(), args: Vec::new() }, Program::arg)
}

impl SleepKeyHold {
    /// Holds the key (`true`) or lets it go back to logind.
    pub fn hold(&mut self, on: bool) {
        if on == self.holder.is_some() {
            return;
        }
        if !on {
            tracing::info!("the sleep key is logind's again");
            self.holder = None;
            return;
        }
        match Service::spawn("systemd-inhibit", &program()) {
            // `cat` says nothing: its output is not watched.
            Ok((service, _output)) => {
                tracing::info!("holding logind off the sleep key: F6 is «Не беспокоить»");
                self.holder = Some(service);
            }
            Err(err) => tracing::warn!(%err, "cannot hold logind off the sleep key: F6 may suspend the computer"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_on_the_suspend_key_only_and_blocks() {
        let p = program();
        assert_eq!(p.path, std::path::PathBuf::from("systemd-inhibit"));
        let args: Vec<_> = p.args.iter().map(|a| a.to_str().unwrap()).collect();
        assert!(args.contains(&"--what=handle-suspend-key") && args.contains(&"--mode=block"));
        assert_eq!(args.last(), Some(&"cat"), "it ends with our pipe");
    }
}
