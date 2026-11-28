// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A player's MPRIS properties (`GetAll` of `org.mpris.MediaPlayer2` and
//! of its `.Player`) as a [`Read`]. Players disagree on types — a length
//! as `x` or `t`, one artist as a string rather than a list, a track id as
//! a path or a string — so every reader takes what comes.

use crate::media::source::Read;
use nova_media::{Can, Status};
use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

pub type Props = HashMap<String, OwnedValue>;

/// The root's and the player's properties as one look.
pub fn read(root: &Props, player: &Props) -> Read {
    let meta = player.get("Metadata").map(|v| dict(v)).unwrap_or_default();
    let m = |key: &str| meta.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let control = player.get("CanControl").and_then(|v| boolean(v)).unwrap_or(true);
    let can = |key: &str| control && player.get(key).and_then(|v| boolean(v)).unwrap_or(false);
    let volume = player.get("Volume").and_then(|v| number(v)).map(|v| v.clamp(0.0, 1.0));
    Read {
        name: root.get("Identity").map(|v| text(v)).unwrap_or_default(),
        desktop: root.get("DesktopEntry").map(|v| text(v)).unwrap_or_default(),
        status: Status::parse(&player.get("PlaybackStatus").map(|v| text(v)).unwrap_or_default()),
        title: m("xesam:title").map(text).unwrap_or_default(),
        artist: m("xesam:artist").map(|v| texts(v).join(", ")).unwrap_or_default(),
        album: m("xesam:album").map(text).unwrap_or_default(),
        length: m("mpris:length").and_then(number).map_or(0, |n| n.max(0.0) as i64),
        position: player.get("Position").and_then(|v| number(v)).map_or(0, |n| n.max(0.0) as i64),
        rate: player.get("Rate").and_then(|v| number(v)).filter(|r| *r > 0.0).unwrap_or(1.0),
        volume,
        can: Can {
            play: can("CanPlay"),
            pause: can("CanPause"),
            next: can("CanGoNext"),
            previous: can("CanGoPrevious"),
            seek: can("CanSeek"),
            raise: root.get("CanRaise").and_then(|v| boolean(v)).unwrap_or(false),
            volume: control && volume.is_some(),
        },
        art_url: m("mpris:artUrl").map(text).unwrap_or_default(),
        track: m("mpris:trackid").map(text).unwrap_or_default(),
    }
}

/// A value inside variants.
fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(b) => inner(b),
        v => v,
    }
}

fn text(v: &Value) -> String {
    match inner(v) {
        Value::Str(s) => s.to_string(),
        Value::ObjectPath(p) => p.to_string(),
        Value::Array(a) => a.inner().first().map(text).unwrap_or_default(),
        _ => String::new(),
    }
}

fn texts(v: &Value) -> Vec<String> {
    match inner(v) {
        Value::Array(a) => a.inner().iter().map(text).filter(|s| !s.is_empty()).collect(),
        other => Some(text(other)).filter(|s| !s.is_empty()).into_iter().collect(),
    }
}

fn number(v: &Value) -> Option<f64> {
    Some(match *inner(v) {
        Value::I64(n) => n as f64,
        Value::U64(n) => n as f64,
        Value::I32(n) => n as f64,
        Value::U32(n) => n as f64,
        Value::I16(n) => n as f64,
        Value::U16(n) => n as f64,
        Value::U8(n) => n as f64,
        Value::F64(n) if n.is_finite() => n,
        _ => return None,
    })
}

fn boolean(v: &Value) -> Option<bool> {
    match inner(v) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn dict(v: &Value) -> Vec<(String, Value<'static>)> {
    match inner(v) {
        Value::Dict(d) => d.iter().filter_map(|(k, v)| Some((text(k), v.try_to_owned().ok()?.into()))).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{Dict, ObjectPath, Signature};

    fn owned(v: Value) -> OwnedValue {
        v.try_to_owned().unwrap()
    }

    fn metadata(entries: Vec<(&str, Value<'static>)>) -> OwnedValue {
        let mut d = Dict::new(&Signature::Str, &Signature::Variant);
        for (k, v) in entries {
            d.add(k, v).unwrap();
        }
        owned(Value::Dict(d))
    }

    #[test]
    fn an_unreadable_volume_does_not_offer_a_volume_control() {
        for value in [Value::from("unknown"), Value::F64(f64::NAN)] {
            let player = Props::from([("Volume".into(), owned(value))]);
            let state = read(&Props::new(), &player);
            assert_eq!(state.volume, None);
            assert!(!state.can.volume);
        }
    }

    #[test]
    fn what_youtube_music_tells_is_read() {
        let root = Props::from([("Identity".into(), owned(Value::from("YouTube Music"))), ("DesktopEntry".into(), owned(Value::from("pear-desktop"))), ("CanRaise".into(), owned(Value::Bool(true)))]);
        let meta = metadata(vec![
            ("xesam:title", Value::from("Numb")),
            ("xesam:artist", Value::from(vec!["Linkin Park", "Jay-Z"])),
            ("xesam:album", Value::from("Meteora")),
            ("mpris:length", Value::I64(185_000_000)),
            ("mpris:artUrl", Value::from("https://lh3.googleusercontent.com/x=w544-h544")),
            ("mpris:trackid", Value::ObjectPath(ObjectPath::try_from("/com/github/th_ch/youtube_music/TrackList/abc").unwrap())),
        ]);
        let player = Props::from([
            ("Metadata".into(), meta),
            ("PlaybackStatus".into(), owned(Value::from("Playing"))),
            ("Position".into(), owned(Value::I64(61_000_000))),
            ("Volume".into(), owned(Value::F64(0.8))),
            ("CanPlay".into(), owned(Value::Bool(true))),
            ("CanPause".into(), owned(Value::Bool(true))),
            ("CanGoNext".into(), owned(Value::Bool(true))),
            ("CanSeek".into(), owned(Value::Bool(false))),
        ]);
        let r = read(&root, &player);
        assert_eq!((r.name.as_str(), r.desktop.as_str(), r.status), ("YouTube Music", "pear-desktop", Status::Playing));
        assert_eq!((r.title.as_str(), r.artist.as_str(), r.album.as_str()), ("Numb", "Linkin Park, Jay-Z", "Meteora"));
        assert_eq!((r.length, r.position, r.rate, r.volume), (185_000_000, 61_000_000, 1.0, Some(0.8)));
        assert_eq!(r.can, Can { play: true, pause: true, next: true, previous: false, seek: false, raise: true, volume: true });
        assert!(r.art_url.starts_with("https://") && r.track.ends_with("/abc"));
    }

    #[test]
    fn odd_types_and_a_player_that_takes_no_control() {
        let meta = metadata(vec![("xesam:artist", Value::from("Земфира")), ("mpris:length", Value::U64(1_000)), ("mpris:trackid", Value::from("/org/x/1"))]);
        let player = Props::from([
            ("Metadata".into(), meta),
            ("CanControl".into(), owned(Value::Bool(false))),
            ("CanPlay".into(), owned(Value::Bool(true))),
            ("Rate".into(), owned(Value::F64(0.0))),
            ("Volume".into(), owned(Value::F64(3.0))),
        ]);
        let r = read(&Props::new(), &player);
        assert_eq!((r.artist.as_str(), r.length, r.track.as_str()), ("Земфира", 1_000, "/org/x/1"));
        assert_eq!(r.status, Status::Stopped, "no status: stopped");
        assert_eq!(r.rate, 1.0, "a rate of 0 is no rate");
        assert_eq!(r.volume, Some(1.0));
        assert_eq!(r.can, Can::default(), "it takes no control: nothing can be done");
    }
}
