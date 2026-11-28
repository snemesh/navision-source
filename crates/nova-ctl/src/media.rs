// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl media`: the session's music players and what the top bar's
//! music capsule does to them — play, pause, skip, seek, volume, the
//! player's window — through the compositor, with the same result on screen.

use nova_ipc::{find_player, Client, MediaAct, MediaInfo, MediaStatus, Request};

pub const USAGE: &str = "nova-ctl media [--json]              music players (the one in the top bar marked ▸)
       nova-ctl media play|pause|toggle|stop|next|prev [PLAYER]
                                            PLAYER: id or words of its name or track; else the bar's
       nova-ctl media seek SECONDS [PLAYER]  move by SECONDS (back when negative)
       nova-ctl media at SECONDS [PLAYER]    go to SECONDS into the track
       nova-ctl media volume PERCENT [PLAYER]
       nova-ctl media open|show [PLAYER]     its window forward; show it in the bar
       nova-ctl media like|dislike [PLAYER]  👍 or 👎 (a player that takes ratings: YouTube Music)
       nova-ctl media on|off                 the music capsule in the top bar (Settings → Стол и Док)";

#[derive(Debug, PartialEq)]
enum Op<'a> {
    List { json: bool },
    Bar(bool),
    Act { act: MediaAct, player: Option<&'a str> },
}

fn parse<'a>(args: &[&'a str]) -> Result<Op<'a>, String> {
    let usage = || format!("usage: {USAGE}");
    let number = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("not a number: {s}"));
    let (act, rest): (MediaAct, &[&str]) = match args {
        [] => return Ok(Op::List { json: false }),
        ["--json"] => return Ok(Op::List { json: true }),
        ["on"] => return Ok(Op::Bar(true)),
        ["off"] => return Ok(Op::Bar(false)),
        ["play", rest @ ..] => (MediaAct::Play, rest),
        ["pause", rest @ ..] => (MediaAct::Pause, rest),
        ["toggle", rest @ ..] => (MediaAct::PlayPause, rest),
        ["stop", rest @ ..] => (MediaAct::Stop, rest),
        ["next", rest @ ..] => (MediaAct::Next, rest),
        ["prev" | "previous", rest @ ..] => (MediaAct::Previous, rest),
        ["open", rest @ ..] => (MediaAct::Open, rest),
        ["show", rest @ ..] => (MediaAct::Pick, rest),
        ["like", rest @ ..] => (MediaAct::Like, rest),
        ["dislike", rest @ ..] => (MediaAct::Dislike, rest),
        ["seek", s, rest @ ..] => (MediaAct::Seek { seconds: number(s)? }, rest),
        ["at", s, rest @ ..] => (MediaAct::SetPosition { seconds: number(s)? }, rest),
        ["volume", p, rest @ ..] => (MediaAct::Volume { percent: p.parse::<u8>().ok().filter(|p| *p <= 100).ok_or_else(|| format!("a volume is 0 to 100: {p}"))? }, rest),
        _ => return Err(usage()),
    };
    match rest {
        [] => Ok(Op::Act { act, player: None }),
        [player] => Ok(Op::Act { act, player: Some(player) }),
        _ => Err(usage()),
    }
}

fn connect() -> Result<Client, String> {
    let path = nova_ipc::socket_path();
    Client::connect_to(&path).map_err(|e| format!("the NovaOS compositor is not reachable at {} ({e})", path.display()))
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let op = parse(args)?;
    let mut c = connect()?;
    match op {
        Op::List { json } => {
            let (players, on) = c.media().map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&players).map_err(|e| e.to_string())?);
            } else {
                print!("{}", describe(&players, on));
            }
        }
        Op::Bar(on) => c.act(&Request::SetMusicBar { on }).map_err(|e| e.to_string())?,
        Op::Act { act, player } => {
            let player = match player {
                Some(key) => {
                    let (players, _) = c.media().map_err(|e| e.to_string())?;
                    Some(find_player(&players, key)?.player.id)
                }
                None => None,
            };
            c.act(&Request::MediaAction { player, action: act }).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// One line per player: id, state, name, track and where it is.
fn describe(players: &[MediaInfo], on: bool) -> String {
    if !on {
        return "the music is off (Settings → Стол и Док → Управление музыкой)\n".into();
    }
    if players.is_empty() {
        return "no player is running\n".into();
    }
    players
        .iter()
        .map(|i| {
            let p = &i.player;
            let state = match p.status {
                MediaStatus::Playing => "playing",
                MediaStatus::Paused => "paused",
                MediaStatus::Stopped => "stopped",
            };
            let track = match (p.title.is_empty(), p.artist.is_empty()) {
                (true, _) => String::new(),
                (false, true) => p.title.clone(),
                (false, false) => format!("{} — {}", p.title, p.artist),
            };
            let at = if p.length > 0 { format!(" {} / {}", clock(p.position), clock(p.length)) } else { String::new() };
            let name = if p.name.is_empty() { &p.bus } else { &p.name };
            let rated = match p.rating {
                Some(nova_ipc::MediaRating::Like) => " 👍",
                Some(nova_ipc::MediaRating::Dislike) => " 👎",
                _ => "",
            };
            format!("{} {:>3}  {state:<8} {name}  {track}{rated}\x1b[2m{at}\x1b[0m\n", if i.shown { "▸" } else { " " }, p.id)
        })
        .collect()
}

fn clock(us: i64) -> String {
    let s = us.max(0) / 1_000_000;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::MediaPlayer;

    #[test]
    fn command_lines_become_acts() {
        assert_eq!(parse(&[]), Ok(Op::List { json: false }));
        assert_eq!(parse(&["off"]), Ok(Op::Bar(false)));
        assert_eq!(parse(&["like"]), Ok(Op::Act { act: MediaAct::Like, player: None }));
        assert_eq!(parse(&["toggle"]), Ok(Op::Act { act: MediaAct::PlayPause, player: None }));
        assert_eq!(parse(&["next", "youtube"]), Ok(Op::Act { act: MediaAct::Next, player: Some("youtube") }));
        assert_eq!(parse(&["seek", "-10"]), Ok(Op::Act { act: MediaAct::Seek { seconds: -10.0 }, player: None }));
        assert_eq!(parse(&["at", "61.5", "2"]), Ok(Op::Act { act: MediaAct::SetPosition { seconds: 61.5 }, player: Some("2") }));
        assert_eq!(parse(&["volume", "40"]), Ok(Op::Act { act: MediaAct::Volume { percent: 40 }, player: None }));
        assert!(parse(&["volume", "140"]).is_err() && parse(&["seek", "x"]).is_err() && parse(&["poke"]).is_err());
        assert!(parse(&["play", "a", "b"]).is_err());
    }

    #[test]
    fn players_read_one_per_line() {
        let p = MediaPlayer { id: 1, name: "YouTube Music".into(), title: "Numb".into(), artist: "Linkin Park".into(), status: MediaStatus::Playing, length: 185_000_000, position: 61_000_000, ..Default::default() };
        let text = describe(&[MediaInfo { player: p, shown: true }], true);
        assert!(text.starts_with("▸   1  playing  YouTube Music  Numb — Linkin Park") && text.contains("1:01 / 3:05"), "{text}");
        assert!(describe(&[], false).contains("off"));
        assert_eq!(describe(&[], true), "no player is running\n");
    }
}
