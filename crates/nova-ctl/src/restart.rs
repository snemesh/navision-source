// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Restarting NovaOS from the command line ([`nova_ipc::Request::Restart`]):
//! now, once no agent works (or, for an update, also once the user is away), call a pending restart off, or see what it
//! waits for — and how many of Claude Desktop's local sessions it stops.

use nova_ipc::RestartAct;

pub const USAGE: &str = "       nova-ctl restart [status|now|later|update|cancel]
                                            restart NovaOS: now, or by itself once no agent of nova-agentd
                                            works (later), and also the user is away and no voice conversation
                                            is on (update: an installed update's); cancel a pending one;
                                            status: what it waits for";

pub const COMMANDS: [&str; 1] = ["restart"];

fn parse(args: &[&str]) -> Result<RestartAct, String> {
    match args {
        [] | ["status"] => Ok(RestartAct::Status),
        ["now"] => Ok(RestartAct::Now),
        ["later" | "when-idle"] => Ok(RestartAct::WhenIdle),
        ["update"] => Ok(RestartAct::Update),
        ["cancel"] => Ok(RestartAct::Cancel),
        _ => Err(format!("usage: {}", USAGE.trim_start())),
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let act = parse(args)?;
    // Counted first: after a restart now there may be no one to tell.
    let local = nova_agent::local::count();
    let info = crate::comp::connect()?.restart(act).map_err(|e| e.to_string())?;
    println!("{}", info.describe(local));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_name_the_acts() {
        assert_eq!(parse(&[]), Ok(RestartAct::Status), "a bare command only asks");
        assert_eq!(parse(&["later"]), Ok(RestartAct::WhenIdle));
        assert_eq!(parse(&["when-idle"]), Ok(RestartAct::WhenIdle));
        assert_eq!(parse(&["now"]), Ok(RestartAct::Now));
        assert_eq!(parse(&["cancel"]), Ok(RestartAct::Cancel));
        assert_eq!(parse(&["update"]), Ok(RestartAct::Update));
        assert!(parse(&["soon"]).is_err());
    }
}
