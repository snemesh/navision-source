// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The compositor's frame statistics from the command line
//! ([`nova_ipc::Request::Profile`]): on and off without a restart, since
//! the session's `NOVA_PROFILE` is set at login, and the last line logged;
//! with them the look's level the frames chose.

pub const USAGE: &str = "       nova-ctl profile [on [--whole]|off] [--json]
                                            frame statistics of the compositor (a `frame stats` line in
                                            its log every 5 s): turn them on or off, or ask; the last line.
                                            --whole: one period until off, whose line off prints";

pub const COMMANDS: [&str; 1] = ["profile"];

/// The statistics switch, `--whole` and `--json`.
type Asked = (Option<bool>, bool, bool);

fn parse(args: &[&str]) -> Result<Asked, String> {
    let json = args.contains(&"--json");
    let rest: Vec<&str> = args.iter().copied().filter(|a| *a != "--json").collect();
    match rest.as_slice() {
        [] | ["status"] => Ok((None, false, json)),
        ["on"] => Ok((Some(true), false, json)),
        ["on", "--whole"] => Ok((Some(true), true, json)),
        ["off"] => Ok((Some(false), false, json)),
        _ => Err(format!("usage: {}", USAGE.trim_start())),
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (on, whole, json) = parse(args)?;
    let s = crate::comp::connect()?.profile(on, whole).map_err(|e| e.to_string())?;
    let (on, last, quality) = (s.on, s.last, s.quality);
    if json {
        println!("{}", serde_json::json!({ "on": on, "last": last, "quality": quality }));
    } else {
        println!("frame statistics {}", if on { "on" } else { "off" });
        if let Some(quality) = quality {
            println!("look level {quality} (frames that miss their vblank step it down: full, frugal, plain, still)");
        }
        if let Some(last) = last {
            println!("{last}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_turn_it_on_or_off() {
        assert_eq!(parse(&[]), Ok((None, false, false)), "a bare command only asks");
        assert_eq!(parse(&["on"]), Ok((Some(true), false, false)));
        assert_eq!(parse(&["on", "--whole"]), Ok((Some(true), true, false)));
        assert_eq!(parse(&["off", "--json"]), Ok((Some(false), false, true)));
        assert_eq!(parse(&["--json"]), Ok((None, false, true)));
        assert!(parse(&["maybe"]).is_err());
        assert!(parse(&["cost-model", "off"]).is_err(), "the cost model is gone");
        assert!(parse(&["early-callbacks", "on"]).is_err(), "a choice taken for good is not offered");
    }
}
