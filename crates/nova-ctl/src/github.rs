// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent github [status|own|token|off]`: where caged agents'
//! GitHub token comes from (`nova_agent::github`). The next session an
//! agent starts takes the choice.

use nova_agent::github::{self, Source};
use std::io::{self, BufRead, IsTerminal, Write};

pub const USAGE: &str = "       nova-ctl agent github              where agents' GitHub comes from (status)
       nova-ctl agent github token        agents get a token of their own, read from stdin
                                          (best a fine-grained one: chosen repositories,
                                          contents and pull requests)
       nova-ctl agent github own          agents get your own gh login (the default)
       nova-ctl agent github off          no GitHub for agents";

pub fn run(args: &[&str]) -> Result<(), String> {
    let path = github::settings_path();
    match args {
        [] | ["status"] => {
            let source = github::source(&path);
            let stored = match github::stored_token() {
                Ok(Some(_)) => "a token of their own is stored",
                Ok(None) => "no token of their own",
                Err(_) => "the keyring did not answer",
            };
            let own = match github::own_token() {
                Ok(Some(_)) => "you are logged in to gh",
                _ => "you are not logged in to gh",
            };
            let what = match source {
                Source::Off => "off: agents commit, you push",
                Source::Token => "their own token",
                Source::Own => "your own gh login",
            };
            println!("agents' GitHub: {what}\n\x1b[2m{stored} · {own}\x1b[0m");
            Ok(())
        }
        ["own"] => {
            github::own_token()?.ok_or("you are not logged in to gh: gh auth login")?;
            github::set_source(&path, Source::Own)?;
            println!("agents get your own gh login, from their next session on");
            Ok(())
        }
        ["token"] => {
            let token = read_token()?;
            github::store_token(&token)?;
            github::set_source(&path, Source::Token)?;
            println!("agents get their own token, from their next session on");
            Ok(())
        }
        ["off"] => {
            github::set_source(&path, Source::Off)?;
            println!("no GitHub for agents from their next session on");
            Ok(())
        }
        _ => Err(USAGE.trim_start().to_string()),
    }
}

/// The token from stdin: asked for on a terminal, piped otherwise.
fn read_token() -> Result<String, String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        print!("token: ");
        let _ = io::stdout().flush();
    }
    let mut line = String::new();
    stdin.lock().read_line(&mut line).map_err(|e| e.to_string())?;
    let token = line.trim().to_owned();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err("a token is one word".into());
    }
    Ok(token)
}
