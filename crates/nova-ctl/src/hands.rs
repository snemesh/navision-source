// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's hands from the command line: a gesture played as a person
//! would on the real pointer and keyboard, waiting for the screen to
//! settle, and where the pointer is ([`nova_ipc::Request::Gesture`]).

use nova_ipc::{Gesture, Pace, DEFAULT_QUIET_MS, DEFAULT_SETTLE_TIMEOUT_MS};

pub const USAGE: &str = "       nova-ctl gesture JSON [--pace human|fast|instant] [--profile P] [--seed N]
                                            the agent's hands: {\"kind\":\"click\",\"at\":{\"x\":100,\"y\":50}},
                                            move/click/drag/scroll/swipe/type/keys; prints completed X Y, or
                                            interrupted: WHY X Y (and fails) when the user took over
       nova-ctl settle [--own | --window ID | --area X,Y,W,H | --min-px N] [QUIET_MS [TIMEOUT_MS]]
                                            wait until nothing on screen changes for QUIET_MS (400);
                                            --own: only NovaOS's own motion and scene, not clients' frames;
                                            --window: only that window's frames;
                                            --area: only what windows redraw there; --min-px: not redraws
                                            smaller than N logical pixels² (a clock, a caret, a spinner);
                                            prints settled MS, or unsettled MS (WHAT LAST CHANGED)
       nova-ctl pointer-at                  where the pointer is: X Y OUTPUT";

pub const COMMANDS: [&str; 3] = ["gesture", "settle", "pointer-at"];

#[derive(Debug, PartialEq)]
enum Op {
    Gesture { gesture: Gesture, pace: Pace, profile: Option<String>, seed: Option<u64> },
    Settle { quiet_ms: u64, timeout_ms: u64, own: bool, window: Option<u64>, area: Option<nova_ipc::Frame>, min_px: Option<u32> },
    PointerAt,
}

fn parse(cmd: &str, args: &[&str]) -> Result<Op, String> {
    let usage = || format!("usage: {}", USAGE.trim_start());
    match (cmd, args) {
        ("gesture", [json, options @ ..]) => {
            let gesture: Gesture = serde_json::from_str(json).map_err(|e| format!("not a gesture: {e}"))?;
            let (mut pace, mut profile, mut seed) = (Pace::Human, None, None);
            let mut rest = options;
            while let [flag, value, more @ ..] = rest {
                match *flag {
                    "--pace" => pace = serde_json::from_value(serde_json::Value::String(value.to_string())).map_err(|_| format!("--pace is human, fast or instant, not {value}"))?,
                    "--profile" => profile = Some(value.to_string()),
                    "--seed" => seed = Some(value.parse().map_err(|_| format!("not a number: {value}"))?),
                    _ => return Err(usage()),
                }
                rest = more;
            }
            if !rest.is_empty() {
                return Err(usage());
            }
            Ok(Op::Gesture { gesture, pace, profile, seed })
        }
        ("settle", rest) => {
            let own = rest.first() == Some(&"--own");
            let mut rest = if own { &rest[1..] } else { rest };
            let (mut window, mut area, mut min_px) = (None, None, None);
            while let [flag @ ("--window" | "--area" | "--min-px"), value, more @ ..] = rest {
                match *flag {
                    "--window" => window = Some(value.parse::<u64>().map_err(|_| format!("not a window id: {value}"))?),
                    "--area" => area = Some(frame(value)?),
                    _ => min_px = Some(value.parse::<u32>().map_err(|_| format!("not a number: {value}"))?),
                }
                rest = more;
            }
            if ((own || window.is_some()) && (area.is_some() || min_px.is_some())) || (own && window.is_some()) {
                return Err(format!("--own, --window and --area/--min-px are each a wait of its own\n{}", usage()));
            }
            if rest.len() > 2 {
                return Err(usage());
            }
            let num = |s: &str| s.parse::<u64>().map_err(|_| format!("not a number: {s}"));
            let quiet_ms = rest.first().map(|s| num(s)).transpose()?.unwrap_or(DEFAULT_QUIET_MS);
            let timeout_ms = rest.get(1).map(|s| num(s)).transpose()?.unwrap_or(DEFAULT_SETTLE_TIMEOUT_MS);
            Ok(Op::Settle { quiet_ms, timeout_ms, own, window, area, min_px })
        }
        ("pointer-at", []) => Ok(Op::PointerAt),
        _ => Err(usage()),
    }
}

/// `X,Y,W,H` in logical pixels.
fn frame(s: &str) -> Result<nova_ipc::Frame, String> {
    let n: Vec<f32> = s.split(',').map(|v| v.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("not X,Y,W,H: {s}"))?;
    match n[..] {
        [x, y, w, h] if w > 0.0 && h > 0.0 => Ok(nova_ipc::Frame { x, y, w, h }),
        _ => Err(format!("not X,Y,W,H with a width and a height: {s}")),
    }
}

pub fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let op = parse(cmd, args)?;
    let mut c = crate::comp::connect()?;
    let fail = |e: nova_ipc::Error| e.to_string();
    match op {
        Op::Gesture { gesture, pace, profile, seed } => {
            let out = c.gesture(gesture, pace, profile, seed).map_err(fail)?;
            let (x, y) = out.pointer;
            match out.interrupted {
                None => println!("completed {x} {y}"),
                Some(why) => return Err(format!("interrupted: {why} {x} {y}")),
            }
        }
        Op::Settle { quiet_ms, timeout_ms, own, window, area, min_px } => {
            let (settled, waited, changing) = match (window, area, min_px) {
                (Some(id), _, _) => c.wait_window_settled(id, quiet_ms, timeout_ms),
                (None, None, None) => c.wait_settled_of(quiet_ms, timeout_ms, own),
                (None, area, min_px) => c.wait_area_settled(area, min_px.unwrap_or(0), quiet_ms, timeout_ms),
            }
            .map_err(fail)?;
            match changing.filter(|_| !settled) {
                Some(what) => println!("unsettled {waited} ({what})"),
                None => println!("{} {waited}", if settled { "settled" } else { "unsettled" }),
            }
        }
        Op::PointerAt => {
            let (x, y, output) = c.pointer_position().map_err(fail)?;
            println!("{x} {y} {output}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::Point;

    #[test]
    fn command_lines() {
        assert_eq!(
            parse("gesture", &[r#"{"kind":"move","to":{"x":3,"y":4}}"#, "--pace", "instant", "--seed", "9"]),
            Ok(Op::Gesture { gesture: Gesture::Move { to: Point::new(3.0, 4.0), target: Default::default() }, pace: Pace::Instant, profile: None, seed: Some(9) })
        );
        assert!(matches!(parse("gesture", &[r#"{"kind":"keys","combo":"ctrl+t"}"#, "--profile", "elderly"]), Ok(Op::Gesture { profile: Some(_), .. })));
        assert!(matches!(parse("gesture", &[r#"{"kind":"swipe","dx":-400,"fingers":4}"#]), Ok(Op::Gesture { gesture: Gesture::Swipe { fingers: 4, .. }, .. })));
        assert!(parse("gesture", &["{}"]).is_err());
        assert!(parse("gesture", &[r#"{"kind":"type","text":"a"}"#, "--pace", "slow"]).is_err());
        assert_eq!(parse("settle", &[]), Ok(Op::Settle { quiet_ms: 400, timeout_ms: 10_000, own: false, window: None, area: None, min_px: None }));
        assert_eq!(parse("settle", &["200", "3000"]), Ok(Op::Settle { quiet_ms: 200, timeout_ms: 3000, own: false, window: None, area: None, min_px: None }));
        assert_eq!(parse("settle", &["--own", "60", "120000"]), Ok(Op::Settle { quiet_ms: 60, timeout_ms: 120_000, own: true, window: None, area: None, min_px: None }));
        assert!(parse("settle", &["1", "2", "3"]).is_err());
        assert_eq!(parse("settle", &["--window", "7", "300"]), Ok(Op::Settle { quiet_ms: 300, timeout_ms: 10_000, own: false, window: Some(7), area: None, min_px: None }));
        let area = Some(nova_ipc::Frame { x: 10.0, y: 20.0, w: 300.0, h: 200.0 });
        assert_eq!(parse("settle", &["--area", "10,20,300,200", "--min-px", "2500"]), Ok(Op::Settle { quiet_ms: 400, timeout_ms: 10_000, own: false, window: None, area, min_px: Some(2500) }));
        assert_eq!(parse("settle", &["--min-px", "900", "100"]), Ok(Op::Settle { quiet_ms: 100, timeout_ms: 10_000, own: false, window: None, area: None, min_px: Some(900) }));
        assert!(parse("settle", &["--area", "1,2,0,4"]).is_err(), "no width");
        assert!(parse("settle", &["--area", "1,2,3"]).is_err());
        assert!(parse("settle", &["--window", "7", "--area", "1,2,3,4"]).is_err(), "one kind of wait");
        assert!(parse("settle", &["--window", "x"]).is_err());
        assert_eq!(parse("pointer-at", &[]), Ok(Op::PointerAt));
        assert!(parse("pointer-at", &["x"]).is_err());
    }
}
