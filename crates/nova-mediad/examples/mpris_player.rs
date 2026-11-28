// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An MPRIS player for checks of the music capsule: a player on the
//! session bus whose every call is printed as a JSON line on stdout, and
//! whose track changes when told on stdin. It plays nothing: its position
//! runs on the clock while it «plays».
//!
//! ```text
//! mpris_player [--name SUFFIX] [--identity TEXT]
//! ```
//!
//! stdout: `{"event":"ready"}`, then `play_pause`, `play`, `pause`, `stop`,
//! `next`, `previous`, `raise`, `seek` (`offset`), `set_position` (`track`,
//! `position`), `volume` (`volume`).
//!
//! stdin, a command a line: `track TITLE|ARTIST|ALBUM|SECONDS|ART_URL`,
//! `status Playing|Paused|Stopped`, `quit`. At the end of stdin it keeps
//! serving.

use serde_json::json;
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    sync::{mpsc, Arc, Mutex},
    time::Instant,
};
use zbus::{
    blocking::connection,
    zvariant::{ObjectPath, OwnedValue, Value},
};

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

struct State {
    identity: String,
    status: String,
    title: String,
    artist: String,
    album: String,
    length: i64,
    art: String,
    track: u32,
    volume: f64,
    /// The position at `since`.
    position: i64,
    since: Instant,
}

impl State {
    fn position(&self) -> i64 {
        let on = if self.status == "Playing" { self.since.elapsed().as_micros() as i64 } else { 0 };
        (self.position + on).min(self.length.max(0))
    }

    /// Pins the position before the status or the track changes.
    fn pin(&mut self) {
        self.position = self.position();
        self.since = Instant::now();
    }
}

type Shared = Arc<Mutex<State>>;

fn say(event: serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{event}");
    let _ = out.flush();
}

struct Root {
    state: Shared,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        say(json!({ "event": "raise" }));
    }
    fn quit(&self) {}
    #[zbus(property)]
    fn identity(&self) -> String {
        self.state.lock().unwrap().identity.clone()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "nova-test-player".into()
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    state: Shared,
    /// Signals to emit, by the thread that owns a blocking connection.
    changed: mpsc::Sender<Signal>,
}

enum Signal {
    Changed,
    Seeked(i64),
}

impl Player {
    fn status(&self, status: &str) {
        let mut s = self.state.lock().unwrap();
        s.pin();
        s.status = status.into();
        drop(s);
        let _ = self.changed.send(Signal::Changed);
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play_pause(&self) {
        say(json!({ "event": "play_pause" }));
        let playing = self.state.lock().unwrap().status == "Playing";
        self.status(if playing { "Paused" } else { "Playing" });
    }
    fn play(&self) {
        say(json!({ "event": "play" }));
        self.status("Playing");
    }
    fn pause(&self) {
        say(json!({ "event": "pause" }));
        self.status("Paused");
    }
    fn stop(&self) {
        say(json!({ "event": "stop" }));
        self.status("Stopped");
    }
    fn next(&self) {
        say(json!({ "event": "next" }));
    }
    fn previous(&self) {
        say(json!({ "event": "previous" }));
    }
    fn seek(&self, offset: i64) {
        say(json!({ "event": "seek", "offset": offset }));
        let mut s = self.state.lock().unwrap();
        s.pin();
        s.position = (s.position + offset).clamp(0, s.length);
        let at = s.position;
        drop(s);
        let _ = self.changed.send(Signal::Seeked(at));
    }
    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        say(json!({ "event": "set_position", "track": track.as_str(), "position": position }));
        let mut s = self.state.lock().unwrap();
        s.pin();
        s.position = position.clamp(0, s.length);
        drop(s);
        let _ = self.changed.send(Signal::Seeked(position));
    }
    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.state.lock().unwrap().status.clone()
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let s = self.state.lock().unwrap();
        let mut m: HashMap<String, OwnedValue> = HashMap::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.into(), v.try_to_owned().unwrap());
        };
        put("mpris:trackid", Value::ObjectPath(ObjectPath::try_from(format!("/org/nova/track/{}", s.track)).unwrap()));
        put("xesam:title", Value::from(s.title.clone()));
        put("xesam:artist", Value::from(vec![s.artist.clone()]));
        put("xesam:album", Value::from(s.album.clone()));
        put("mpris:length", Value::I64(s.length));
        if !s.art.is_empty() {
            put("mpris:artUrl", Value::from(s.art.clone()));
        }
        m
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.state.lock().unwrap().volume
    }
    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        say(json!({ "event": "volume", "volume": volume }));
        self.state.lock().unwrap().volume = volume;
        let _ = self.changed.send(Signal::Changed);
    }
    #[zbus(property)]
    fn position(&self) -> i64 {
        self.state.lock().unwrap().position()
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn main() -> zbus::Result<()> {
    let mut suffix = format!("nova_test.instance{}", std::process::id());
    let mut identity = "Nova Test Player".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--name" => suffix = args.next().expect("--name needs a value"),
            "--identity" => identity = args.next().expect("--identity needs a value"),
            other => {
                eprintln!("usage: mpris_player [--name SUFFIX] [--identity TEXT] (not {other})");
                std::process::exit(2);
            }
        }
    }
    let state: Shared = Arc::new(Mutex::new(State {
        identity,
        status: "Stopped".into(),
        title: String::new(),
        artist: String::new(),
        album: String::new(),
        length: 0,
        art: String::new(),
        track: 0,
        volume: 1.0,
        position: 0,
        since: Instant::now(),
    }));
    let (changed, signals) = mpsc::channel();
    let conn = connection::Builder::session()?
        .serve_at(PATH, Root { state: state.clone() })?
        .serve_at(PATH, Player { state: state.clone(), changed: changed.clone() })?
        .name(format!("org.mpris.MediaPlayer2.{suffix}"))?
        .build()?;
    let emitter = conn.clone();
    std::thread::spawn(move || {
        for signal in signals {
            let result = match signal {
                // Which ones changed does not matter to NovaOS: it reads them all.
                Signal::Changed => emitter.emit_signal(None::<&str>, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &(PLAYER, HashMap::<String, OwnedValue>::new(), vec!["PlaybackStatus".to_string()])),
                Signal::Seeked(at) => emitter.emit_signal(None::<&str>, PATH, PLAYER, "Seeked", &(at,)),
            };
            if let Err(err) = result {
                eprintln!("mpris_player: cannot emit: {err}");
            }
        }
    });
    say(json!({ "event": "ready" }));
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let (command, rest) = line.trim().split_once(' ').map_or((line.trim(), ""), |(c, r)| (c, r.trim()));
        match command {
            "track" => {
                let parts: Vec<&str> = rest.split('|').collect();
                let mut s = state.lock().unwrap();
                s.pin();
                s.title = parts.first().unwrap_or(&"").to_string();
                s.artist = parts.get(1).unwrap_or(&"").to_string();
                s.album = parts.get(2).unwrap_or(&"").to_string();
                s.length = parts.get(3).and_then(|n| n.parse::<i64>().ok()).unwrap_or(0) * 1_000_000;
                s.art = parts.get(4).unwrap_or(&"").to_string();
                s.track += 1;
                s.position = 0;
                drop(s);
                let _ = changed.send(Signal::Changed);
            }
            "status" => {
                let mut s = state.lock().unwrap();
                s.pin();
                s.status = rest.to_owned();
                drop(s);
                let _ = changed.send(Signal::Changed);
            }
            "quit" => std::process::exit(0),
            "" => {}
            other => eprintln!("mpris_player: unknown command {other}"),
        }
    }
    loop {
        std::thread::park();
    }
}
