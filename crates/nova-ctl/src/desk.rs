// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стол агента» from the command line: the agent's own NovaOS in a window
//! of the user's ([`nova_ipc::Request::AgentDesk`]). The user's compositor
//! opens and closes it; the desk's own control socket, printed here, is
//! what other commands take to act on it
//! (`NOVA_COMP_SOCKET=… nova-ctl windows`).

use nova_ipc::{DeskAction, DeskInfo, NotReady};

pub const USAGE: &str = "       nova-ctl desk open [WxH] [--json]   «Стол агента»: the agent's own NovaOS in a window (70% of the
                                            work area unless WxH); waits until it answers, prints its sockets
       nova-ctl desk close                  close it (apps in it lose their desktop)
       nova-ctl desk status [--json]        whether it runs, its window and sockets
                                            (act on it: NOVA_COMP_SOCKET=SOCKET nova-ctl …)";

pub const COMMANDS: [&str; 1] = ["desk"];

#[derive(Debug, PartialEq)]
struct Op {
    action: DeskAction,
    size: Option<(u32, u32)>,
    json: bool,
}

fn parse(args: &[&str]) -> Result<Op, String> {
    let usage = || format!("usage: {}", USAGE.trim_start());
    let (action, rest) = match args {
        ["open", rest @ ..] => (DeskAction::Open, rest),
        ["close", rest @ ..] => (DeskAction::Close, rest),
        ["status", rest @ ..] | rest @ [] => (DeskAction::Status, rest),
        _ => return Err(usage()),
    };
    let mut op = Op { action, size: None, json: false };
    for &arg in rest {
        match arg {
            "--json" => op.json = true,
            size if action == DeskAction::Open && op.size.is_none() => {
                let (w, h) = size.split_once('x').ok_or_else(usage)?;
                op.size = Some((w.parse().map_err(|_| usage())?, h.parse().map_err(|_| usage())?));
            }
            _ => return Err(usage()),
        }
    }
    Ok(op)
}

pub fn run(_cmd: &str, args: &[&str]) -> Result<(), String> {
    let op = parse(args)?;
    let mut c = crate::comp::connect()?;
    let info = c.agent_desk(op.action, op.size).map_err(|e| e.to_string())?;
    if op.action == DeskAction::Open {
        // As long as it runs: a busy machine starts it slowly.
        let alive = || match c.agent_desk(DeskAction::Status, None) {
            Ok(i) if i.running => Ok(()),
            Ok(_) => Err("it exited while starting (the session log says why)".to_string()),
            Err(e) => Err(format!("the desktop no longer answers ({e})")),
        };
        match nova_ipc::wait_starting(std::path::Path::new(&info.socket), nova_ipc::START_PATIENCE, alive) {
            Ok(_) => {}
            Err(e @ NotReady::Gone(_)) => return Err(format!("the agent desk did not start: {e}")),
            Err(e) => return Err(format!("the agent desk on {} {e}; it is left open (nova-ctl desk close ends it)", info.socket)),
        }
    }
    let info = if op.action == DeskAction::Status { info } else { c.agent_desk(DeskAction::Status, None).map_err(|e| e.to_string())? };
    if op.json {
        println!("{}", serde_json::to_string(&info).map_err(|e| e.to_string())?);
    } else {
        println!("{}", describe(&info));
    }
    Ok(())
}

fn describe(info: &DeskInfo) -> String {
    if !info.running {
        return format!("closed\nsocket {}", info.socket);
    }
    let window = info.window.map_or("starting".to_string(), |id| format!("window {id}"));
    format!("running · {window}\nwayland {}\nsocket {}", info.wayland, info.socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desk_command_lines() {
        assert_eq!(parse(&["open"]), Ok(Op { action: DeskAction::Open, size: None, json: false }));
        assert_eq!(parse(&["open", "1600x1000", "--json"]), Ok(Op { action: DeskAction::Open, size: Some((1600, 1000)), json: true }));
        assert_eq!(parse(&[]), Ok(Op { action: DeskAction::Status, size: None, json: false }));
        assert_eq!(parse(&["status", "--json"]), Ok(Op { action: DeskAction::Status, size: None, json: true }));
        assert_eq!(parse(&["close"]).map(|o| o.action), Ok(DeskAction::Close));
        assert!(parse(&["close", "800x600"]).is_err(), "only open takes a size");
        assert!(parse(&["open", "big"]).is_err());
        assert!(parse(&["teleport"]).is_err());
    }

    #[test]
    fn status_names_the_socket_to_act_on() {
        let info = DeskInfo { running: true, window: Some(3), pid: None, wayland: "wayland-nova-agent".into(), socket: "/run/x/nova/comp-wayland-nova-agent.sock".into() };
        assert_eq!(describe(&info), "running · window 3\nwayland wayland-nova-agent\nsocket /run/x/nova/comp-wayland-nova-agent.sock");
        assert!(describe(&DeskInfo { running: false, ..info }).starts_with("closed"));
    }
}
