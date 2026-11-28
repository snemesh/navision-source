// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent profiles | profile add | profile rm`: System Brain's LLM
//! profiles (the user's own model servers) from the command line, through
//! the same store as the Помощник window (`nova_agent::profiles`). The key
//! is read from stdin, never taken as an argument.

use nova_agent::{
    profiles::{Profile, Profiles, Runner},
    ApiKind,
};
use std::io::{self, BufRead, IsTerminal, Write};

pub const USAGE: &str = "       nova-ctl agent profiles            LLM profiles (your own model servers)
       nova-ctl agent profile add NAME --kind anthropic|openai --url URL [--model M] [--slots N] [--about TEXT]
                                          add or change a profile; the key is read from stdin;
                                          --slots: tasks of the dispatcher it takes at once (0: no limit),
                                          --about: what the dispatcher is told it is good for
       nova-ctl agent profile rm NAME     remove a profile and its key";

pub fn list() -> Result<(), String> {
    let store = Profiles::user();
    let profiles = store.list()?;
    if profiles.is_empty() {
        println!("no profiles; add one: nova-ctl agent profile add NAME --kind anthropic|openai --url URL");
    }
    for p in profiles {
        let key = match store.has_key(&p.name) {
            Ok(true) => "key in keyring",
            Ok(false) => "no key",
            Err(_) => "keyring unavailable",
        };
        let slots = p.runner.slots.map_or(String::new(), |n| format!(" · {n} at once"));
        println!("{:<16} {:<9} {:<7} {}  \x1b[2m{} · {key}{slots}\x1b[0m", p.name, p.kind.word(), p.kind.provider().label(), p.base_url, p.model.as_deref().unwrap_or("default model"));
        if !p.runner.about.is_empty() {
            println!("{:<16} \x1b[2m{}\x1b[0m", "", p.runner.about);
        }
    }
    Ok(())
}

pub fn add(name: &str, args: &[&str]) -> Result<(), String> {
    let Options { kind, base_url, model, slots, about } = options(args)?;
    let store = Profiles::user();
    let existing = store.get(name)?;
    // What is not named stays as it was.
    let was = existing.as_ref().map(|p| p.runner.clone()).unwrap_or_default();
    let runner = Runner { slots: slots.unwrap_or(was.slots), about: about.unwrap_or(was.about) };
    let key = read_key(existing.is_some())?;
    if key.is_none() && existing.is_none() {
        return Err("a new profile needs a key (any word for a server without one)".into());
    }
    // Its window, set on the profile's form, stays too.
    let window = existing.as_ref().and_then(|p| p.window);
    let profile = Profile { aliases: Vec::new(), window, name: name.into(), kind, base_url, model, runner };
    store.save(profile, key.as_deref(), existing.map(|p| p.name).as_deref())?;
    println!("profile {name} saved; use it: nova-ctl agent --profile {name} \"…\"");
    Ok(())
}

pub fn remove(name: &str) -> Result<(), String> {
    let store = Profiles::user();
    if store.get(name)?.is_none() {
        return Err(format!("no profile {name}"));
    }
    store.delete(name)
}

/// The key from stdin: asked for on a terminal (an empty line keeps the
/// one there is when `keep`), piped otherwise.
fn read_key(keep: bool) -> Result<Option<String>, String> {
    let stdin = io::stdin();
    let terminal = stdin.is_terminal();
    // Typed on a terminal, the key is not echoed.
    let echo = |on: bool| drop(std::process::Command::new("stty").arg(if on { "echo" } else { "-echo" }).status());
    if terminal {
        print!("key{}: ", if keep { " (empty: keep the current one)" } else { "" });
        let _ = io::stdout().flush();
        echo(false);
    }
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    if terminal {
        echo(true);
        println!();
    }
    read.map_err(|e| e.to_string())?;
    Ok(Some(line.trim().to_string()).filter(|k| !k.is_empty()))
}

/// The CLI that runs profile `name`, to create its session with.
pub fn provider_of(name: &str) -> Result<nova_agent::Provider, String> {
    let profile = Profiles::user().get(name)?.ok_or_else(|| format!("no profile {name}; see nova-ctl agent profiles"))?;
    Ok(profile.kind.provider())
}

/// `add`'s options.
#[derive(Debug, PartialEq)]
struct Options {
    kind: ApiKind,
    base_url: String,
    model: Option<String>,
    /// `Some(None)`: no limit; `None`: not named.
    slots: Option<Option<u32>>,
    about: Option<String>,
}

/// `add`'s options: the API, the address, the model and how the
/// dispatcher uses it.
fn options(args: &[&str]) -> Result<Options, String> {
    let (mut kind, mut url, mut model, mut slots, mut about) = (None, None, None, None, None);
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        let mut val = || args.next().map(|v| v.to_string()).ok_or(format!("{a} needs a value"));
        match a {
            "--kind" => kind = Some(ApiKind::from_word(&val()?).ok_or("--kind is anthropic or openai")?),
            "--url" => url = Some(val()?),
            "--model" => model = Some(val()?),
            "--slots" => slots = Some(Some(val()?.parse::<u32>().map_err(|_| "--slots is a number")?).filter(|n| *n > 0)),
            "--about" => about = Some(val()?),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    match (kind, url) {
        (Some(kind), Some(base_url)) => Ok(Options { kind, base_url, model, slots, about }),
        _ => Err(format!("--kind and --url are needed\n{USAGE}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_takes_a_kind_an_address_and_maybe_a_model() {
        let o = options(&["--kind", "openai", "--url", "http://gpu:8000/v1", "--model", "qwen3"]).unwrap();
        assert_eq!(o, Options { kind: ApiKind::OpenAi, base_url: "http://gpu:8000/v1".into(), model: Some("qwen3".into()), slots: None, about: None });
        let o = options(&["--kind", "anthropic", "--url", "http://h:8080", "--slots", "1", "--about", "фон"]).unwrap();
        assert_eq!((o.slots, o.about.as_deref()), (Some(Some(1)), Some("фон")));
        assert_eq!(options(&["--kind", "openai", "--url", "x", "--slots", "0"]).unwrap().slots, Some(None), "0: no limit");
        assert!(options(&["--kind", "openai", "--url", "x", "--slots", "one"]).unwrap_err().contains("number"));
        assert!(options(&["--kind", "gemini", "--url", "x"]).unwrap_err().contains("anthropic or openai"));
        assert!(options(&["--url", "x"]).unwrap_err().contains("needed"));
        assert!(options(&["--key", "sk"]).unwrap_err().contains("unknown option"), "no key on the command line");
    }
}
