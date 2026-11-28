// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-keyring`: the keyring from a terminal or a script.
//!
//!   nova-keyring status             every keyring, locked or not, and the default
//!   nova-keyring find K V [K V…]    where a key stands: unlocked, locked, missing
//!   nova-keyring wait K V [K V…]    sleep while that key is locked, then say where it stands
//!   nova-keyring adopt [--yes]      fold stray keyrings into login (docs/adr/0002-keyring-login.md)
//!
//! Nothing here unlocks or shows a dialog. Exit codes of `find`: 0 found
//! unlocked, 3 locked, 4 missing, 5 the keyring did not answer.

use nova_keyring::{
    adopt,
    secrets::{Found, Secrets},
};
use std::process::ExitCode;

const USAGE: &str = "nova-keyring status | find|wait KEY VALUE [KEY VALUE…] | adopt [--yes]";

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("status") => status(),
        Some("find") => return find(&args[1..], false),
        Some("wait") => return find(&args[1..], true),
        Some("adopt") => fold(args.get(1).is_some_and(|a| a == "--yes")),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> Result<(), String> {
    let s = Secrets::session().map_err(|e| e.to_string())?;
    let default = s.alias("default").map_err(|e| e.to_string())?;
    for c in s.collections().map_err(|e| e.to_string())? {
        let mark = if default.as_ref() == Some(&c.path) { " (default)" } else { "" };
        let state = if c.locked { "заперта" } else { "отперта" };
        println!("{}\t«{}»\t{state}{mark}", c.path.as_str(), c.label);
    }
    Ok(())
}

fn find(pairs: &[String], wait: bool) -> ExitCode {
    if pairs.is_empty() || !pairs.len().is_multiple_of(2) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let attrs: Vec<(&str, &str)> = pairs.chunks(2).map(|p| (p[0].as_str(), p[1].as_str())).collect();
    let found = if wait { Secrets::session().and_then(|s| s.wait_unlocked(&attrs)) } else { nova_keyring::secrets::find(&attrs) };
    match found {
        Ok(Found::Unlocked) => {
            println!("unlocked");
            ExitCode::SUCCESS
        }
        Ok(Found::Locked) => {
            println!("locked");
            ExitCode::from(3)
        }
        Ok(Found::Missing) => {
            println!("missing");
            ExitCode::from(4)
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(5)
        }
    }
}

fn fold(yes: bool) -> Result<(), String> {
    let s = Secrets::session().map_err(|e| e.to_string())?;
    let default = s.alias("default").map_err(|e| e.to_string())?;
    let collections = s.collections().map_err(|e| e.to_string())?;
    let plan = adopt::plan(&collections, default.as_ref().map(|p| p.as_str())).map_err(|e| e.to_string())?;
    if plan.strays.is_empty() && !plan.move_default {
        println!("Всё уже в связке «login», она — связка по умолчанию.");
        return Ok(());
    }
    for c in &plan.strays {
        println!("перенести в login и удалить: «{}» ({})", c.label, c.path.as_str());
    }
    if plan.move_default {
        println!("связкой по умолчанию станет login");
    }
    if !yes {
        println!("Ничего не сделано. Запустите с --yes, чтобы выполнить.");
        return Ok(());
    }
    let data = nova_paths::xdg::data_home();
    let keyrings = data.join("keyrings");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let backup = data.join(format!("keyrings.before-adopt-{stamp}"));
    let report = adopt::run(&s, &plan, &keyrings, &backup).map_err(|e| e.to_string())?;
    println!("Перенесено записей: {}, оставлено более новых в login: {}.", report.copied, report.kept);
    for d in &report.deleted {
        println!("удалена {d}");
    }
    if let Some(b) = &report.backup {
        println!("Копия прежних файлов связок: {}", b.display());
    }
    Ok(())
}
