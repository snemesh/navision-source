// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl tray`: the programs in the tray and what the user does to
//! their icons — clicks, the wheel, the menu and its lines — through the
//! compositor, with the same result on screen.

use nova_ipc::{describe_menu, find_line, find_tray, Client, Request, TrayAct, TrayInfo, TrayStatus};

pub const USAGE: &str = "nova-ctl tray [--json]               programs in the tray (ITEM: id or words of its name)
       nova-ctl tray activate|secondary|context-menu ITEM
                                            a left or middle click, or the program's own menu
       nova-ctl tray scroll ITEM STEPS [--horizontal]
       nova-ctl tray menu ITEM [--json]     open its menu and print its lines
       nova-ctl tray pick ITEM LINE         click a line of its menu (id or words of the label)
       nova-ctl tray close ITEM             close its menu";

#[derive(Debug, PartialEq)]
enum Op<'a> {
    List { json: bool },
    /// An act on the icon `item` names.
    Act { item: &'a str, act: TrayAct },
    Menu { item: &'a str, json: bool },
    /// A line of the icon's menu, by id or words.
    Pick { item: &'a str, line: &'a str },
}

fn parse<'a>(args: &[&'a str]) -> Result<Op<'a>, String> {
    let usage = || format!("usage: {USAGE}");
    Ok(match args {
        [] => Op::List { json: false },
        ["--json"] => Op::List { json: true },
        ["activate", item] => Op::Act { item, act: TrayAct::Activate },
        ["secondary", item] => Op::Act { item, act: TrayAct::SecondaryActivate },
        ["context-menu", item] => Op::Act { item, act: TrayAct::ContextMenu },
        ["close", item] => Op::Act { item, act: TrayAct::CloseMenu },
        ["scroll", item, steps, rest @ ..] => {
            let delta = steps.parse().map_err(|_| format!("not a number of steps: {steps}"))?;
            let horizontal = match rest {
                [] => false,
                ["--horizontal"] => true,
                _ => return Err(usage()),
            };
            Op::Act { item, act: TrayAct::Scroll { delta, horizontal } }
        }
        ["menu", item] => Op::Menu { item, json: false },
        ["menu", item, "--json"] => Op::Menu { item, json: true },
        ["pick", item, line] => Op::Pick { item, line },
        _ => return Err(usage()),
    })
}

fn connect() -> Result<Client, String> {
    let path = nova_ipc::socket_path();
    Client::connect_to(&path).map_err(|e| format!("the NovaOS compositor is not reachable at {} ({e})", path.display()))
}

/// The icon `key` names, among those in the tray now.
fn item(c: &mut Client, key: &str) -> Result<TrayInfo, String> {
    let items = c.tray().map_err(|e| e.to_string())?;
    find_tray(&items, key).cloned()
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let op = parse(args)?;
    let mut c = connect()?;
    match op {
        Op::List { json } => {
            let items = c.tray().map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?);
            } else {
                print!("{}", describe(&items));
            }
        }
        Op::Act { item: key, act } => {
            let id = item(&mut c, key)?.id;
            c.act(&Request::TrayAction { id, action: act }).map_err(|e| e.to_string())?;
        }
        Op::Menu { item: key, json } => {
            let id = item(&mut c, key)?.id;
            let menu = c.tray_menu(id).map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&menu).map_err(|e| e.to_string())?);
            } else {
                print!("{}", describe_menu(&menu));
            }
        }
        Op::Pick { item: key, line } => {
            let id = item(&mut c, key)?.id;
            // A line named by its words needs the menu; an id goes as it is.
            let line = match line.parse::<i32>() {
                Ok(n) => n,
                Err(_) => find_line(&c.tray_menu(id).map_err(|e| e.to_string())?, line)?,
            };
            c.act(&Request::TrayAction { id, action: TrayAct::Pick { item: line } }).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// One line per program: id, status, name, what it says.
fn describe(items: &[TrayInfo]) -> String {
    if items.is_empty() {
        return "the tray is empty\n".into();
    }
    items
        .iter()
        .map(|i| {
            let status = match i.status {
                TrayStatus::Passive => "hidden",
                TrayStatus::Active => "shown",
                TrayStatus::NeedsAttention => "attention",
            };
            let name = if i.title.is_empty() { &i.app } else { &i.title };
            let tip = i.tooltip.lines().filter(|l| *l != name).collect::<Vec<_>>().join(" · ");
            let menu = if i.menu { "" } else { "  (no menu)" };
            format!("{:>4}  {status:<9} {name}  \x1b[2m{}{}{menu}\x1b[0m\n", i.id, i.app, if tip.is_empty() { String::new() } else { format!(" · {tip}") })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_become_acts() {
        assert_eq!(parse(&[]), Ok(Op::List { json: false }));
        assert_eq!(parse(&["--json"]), Ok(Op::List { json: true }));
        assert_eq!(parse(&["activate", "telegram"]), Ok(Op::Act { item: "telegram", act: TrayAct::Activate }));
        assert_eq!(parse(&["secondary", "3"]), Ok(Op::Act { item: "3", act: TrayAct::SecondaryActivate }));
        assert_eq!(parse(&["context-menu", "3"]), Ok(Op::Act { item: "3", act: TrayAct::ContextMenu }));
        assert_eq!(parse(&["scroll", "3", "-2"]), Ok(Op::Act { item: "3", act: TrayAct::Scroll { delta: -2, horizontal: false } }));
        assert_eq!(parse(&["scroll", "3", "1", "--horizontal"]), Ok(Op::Act { item: "3", act: TrayAct::Scroll { delta: 1, horizontal: true } }));
        assert_eq!(parse(&["menu", "nm"]), Ok(Op::Menu { item: "nm", json: false }));
        assert_eq!(parse(&["pick", "nm", "Выход"]), Ok(Op::Pick { item: "nm", line: "Выход" }));
        assert_eq!(parse(&["close", "nm"]), Ok(Op::Act { item: "nm", act: TrayAct::CloseMenu }));
        assert!(parse(&["scroll", "3", "x"]).is_err() && parse(&["poke", "3"]).is_err());
    }

    #[test]
    fn programs_read_one_per_line() {
        let item = |id, status, title: &str| TrayInfo { id, app: "app".into(), title: title.into(), tooltip: format!("{title}\n2 новых"), status, menu: id != 2, frame: None };
        let text = describe(&[item(1, TrayStatus::Active, "Telegram"), item(2, TrayStatus::Passive, "")]);
        assert!(text.contains("   1  shown     Telegram") && text.contains("2 новых"), "{text}");
        assert!(text.contains("   2  hidden    app") && text.contains("(no menu)"), "{text}");
        assert_eq!(describe(&[]), "the tray is empty\n");
    }
}
