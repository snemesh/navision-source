// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Music: the session's players (YouTube Music, Spotify, a video in a
//! browser) and what the top bar's music capsule does to them — play,
//! pause, skip, seek, volume, the player's window — and the capsule itself
//! on or off.

use super::{text, Args, Tool, ToolSet};
use crate::host::{connect, nova};
use nova_ipc::{find_player, MediaAct, Request};
use serde_json::Value;

pub struct Media;

impl ToolSet for Media {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("media", "List the music players of the session (YouTube Music, Spotify, a video playing in Firefox or Chrome — anything speaking MPRIS): id, name, status (playing, paused, stopped), title, artist, album, position and length in microseconds, volume 0–1, what it can do, and which one the top bar's music capsule shows (`shown`). Also says whether the music capsule is on.").read_only().json(),
            Tool::new(
                "media_action",
                "Do to a music player what the top bar's music capsule does: \"play_pause\", \"play\", \"pause\", \"stop\", \"next\", \"previous\", \"seek\" (by `seconds`, back when negative), \"set_position\" (to `seconds` into the track), \"volume\" (the player's own volume, `percent` 0–100; the system volume is set_system), \"open\" (bring its window forward), \"show\" (show it in the top bar), \"like\" / \"dislike\" (👍 / 👎, only for a player whose `rating` is set — YouTube Music; on the rating given they take it back). \"turn_on\" / \"turn_off\" switch the music capsule itself (Settings → Стол и Док → Управление музыкой). Without `player`, the one the bar shows.",
            )
            .arg("action", "string", "play_pause | play | pause | stop | next | previous | seek | set_position | volume | open | show | like | dislike | turn_on | turn_off")
            .optional("player", "string", "The player: its id from the media tool, or words of its name or track (e.g. \"youtube\"); default: the one in the top bar")
            .optional("seconds", "number", "For seek and set_position")
            .optional("percent", "integer", "For volume: 0 to 100")
            .json(),
        ]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "media" => list(),
            "media_action" => action(&Args(args)),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

fn list() -> Result<String, String> {
    let (players, on) = connect()?.media().map_err(nova)?;
    if !on {
        return Ok("The music capsule is off (Settings → Стол и Док); turn it on with media_action turn_on to see the players.".into());
    }
    if players.is_empty() {
        return Ok("No music player is running. YouTube Music (Pear Desktop), Spotify or a browser playing media would show here.".into());
    }
    serde_json::to_string_pretty(&players).map_err(|e| e.to_string())
}

/// What `action` asks for a player; `Err(Some(on))` for the capsule itself.
fn act(a: &Args) -> Result<Result<MediaAct, bool>, String> {
    let seconds = || a.number("seconds").map_err(|_| "seek and set_position need seconds".to_string());
    Ok(Ok(match a.text("action")?.as_str() {
        "play_pause" | "toggle" => MediaAct::PlayPause,
        "play" => MediaAct::Play,
        "pause" => MediaAct::Pause,
        "stop" => MediaAct::Stop,
        "next" => MediaAct::Next,
        "previous" | "prev" => MediaAct::Previous,
        "seek" => MediaAct::Seek { seconds: seconds()? },
        "set_position" => MediaAct::SetPosition { seconds: seconds()? },
        "volume" => {
            let p = a.number("percent").map_err(|_| "volume needs percent".to_string())?;
            if !(0.0..=100.0).contains(&p) {
                return Err("percent is 0 to 100".into());
            }
            MediaAct::Volume { percent: p.round() as u8 }
        }
        "open" => MediaAct::Open,
        "show" => MediaAct::Pick,
        "like" => MediaAct::Like,
        "dislike" => MediaAct::Dislike,
        "turn_on" => return Ok(Err(true)),
        "turn_off" => return Ok(Err(false)),
        other => return Err(format!("unknown action {other}")),
    }))
}

fn action(a: &Args) -> Result<String, String> {
    let act = act(a)?;
    let mut c = connect()?;
    let act = match act {
        Ok(act) => act,
        Err(on) => {
            c.act(&Request::SetMusicBar { on }).map_err(nova)?;
            return Ok(format!("The music capsule is {}.", if on { "on" } else { "off" }));
        }
    };
    let (players, _) = c.media().map_err(nova)?;
    let key = match &a.0["player"] {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let player = match key {
        Some(key) => find_player(&players, &key)?,
        None => players.iter().find(|p| p.shown).ok_or("nothing is playing: no player is shown in the top bar")?,
    };
    let (id, name) = (player.player.id, player.player.name.clone());
    c.act(&Request::MediaAction { player: Some(id), action: act }).map_err(nova)?;
    Ok(format!("Done to {name}; the media tool shows its state once the player has answered."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn actions_are_read_before_anything_is_asked() {
        assert_eq!(act(&Args(&json!({ "action": "next" }))), Ok(Ok(MediaAct::Next)));
        assert_eq!(act(&Args(&json!({ "action": "seek", "seconds": -15 }))), Ok(Ok(MediaAct::Seek { seconds: -15.0 })));
        assert_eq!(act(&Args(&json!({ "action": "volume", "percent": 35 }))), Ok(Ok(MediaAct::Volume { percent: 35 })));
        assert_eq!(act(&Args(&json!({ "action": "turn_off" }))), Ok(Err(false)));
        assert!(act(&Args(&json!({ "action": "seek" }))).is_err(), "seek needs seconds");
        assert!(act(&Args(&json!({ "action": "volume", "percent": 300 }))).is_err());
        assert!(act(&Args(&json!({ "action": "dance" }))).is_err());
        assert!(Media.call("media_action", &json!({ "action": "dance" })).unwrap().is_err());
        assert!(Media.call("windows", &json!({})).is_none());
    }
}
