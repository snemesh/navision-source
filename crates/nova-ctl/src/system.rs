// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl system` and `nova-ctl control`: Wi‑Fi, Bluetooth, sound,
//! brightness, batteries, Фокус and the night mode, read and changed through
//! the compositor the way the control centre does, and the control centre
//! itself, opened and driven by its keys.

use nova_ipc::{BluetoothSet, Client, ControlKey, FocusMode, Request, SystemChange, SystemState};
use nova_system::{Battery, Cell, Charge, Headset, HeadsetSet, JoinStep, MicSide, NoiseMode, PairStep, Part, Passphrase, Playback, Wear};
use std::io::BufRead;

pub const USAGE: &str = "nova-ctl system [--json]             Wi‑Fi, Bluetooth, sound, brightness, batteries and watts
       nova-ctl system wifi|bluetooth on|off
       nova-ctl system wifi scan on|off     search for networks nearby (needs nova-wifid)
       nova-ctl system wifi join SSID [--hidden] [--password-stdin]
                                            join a network (a hidden one by its name); the password
                                            is the first line of stdin
       nova-ctl system wifi forget SSID     forget a network NovaOS saved
       nova-ctl system bluetooth scan on|off
                                            search for devices nearby (stops ~10 s after the last request)
       nova-ctl system bluetooth pair|forget|connect|disconnect ADDRESS
       nova-ctl system bluetooth confirm yes|no
                                            answer the pairing's code, or cancel it
       nova-ctl system bluetooth name NAME  the computer's name, as other devices see it
       nova-ctl system bluetooth visible on|off
                                            visible to devices searching nearby (for a few minutes)
       nova-ctl system bluetooth auto ADDRESS on|off
                                            a paired device connects by itself, or waits
       nova-ctl system bluetooth rescan|reset
                                            search over again; the adapter off and on
       nova-ctl system bluetooth headset ADDRESS noise off|anc|transparency|adaptive
       nova-ctl system bluetooth headset ADDRESS conversation|one-bud on|off
       nova-ctl system bluetooth headset ADDRESS mic auto|left|right
                                            a connected headset's own features (AirPods; what it
                                            offers is under `headsets`)
       nova-ctl system volume PERCENT       the default output (up to 150)
       nova-ctl system mute on|off|toggle
       nova-ctl system volume up|down       a step of 5 %, as the volume keys
       nova-ctl system output ID            send sound there (ids in `nova-ctl system`)
       nova-ctl system input ID             record from there: the default microphone (ids under `inputs`)
       nova-ctl system stream ID PERCENT|mute|unmute
                                            a program's own volume (ids under `streams`)
       nova-ctl system brightness PERCENT   the monitors that answer DDC/CI
       nova-ctl system media play|pause|toggle|stop|next|previous
                                            the media player, as the keys ⏮ ⏯ ⏭
       nova-ctl system focus on|off|work|sleep|personal
                                            Фокус («Не беспокоить» or a mode)
       nova-ctl system night on|off         the night mode
       nova-ctl control [open|close] [KEY...]
                                            the control centre; KEY: up down left right enter esc";

#[derive(Debug, PartialEq)]
enum Op {
    Show { json: bool },
    Act(Request),
    /// Join `ssid` (`hidden`: a network that does not tell its name) with
    /// the password read from stdin.
    JoinAsking { ssid: String, hidden: bool },
}

fn parse(args: &[&str]) -> Result<Op, String> {
    let switch = |word: &str| match word {
        "on" => Ok(true),
        "off" => Ok(false),
        other => Err(format!("on or off, not {other}")),
    };
    let percent = |word: &str| word.trim_end_matches('%').parse::<u8>().map_err(|_| format!("not a percentage: {word}"));
    Ok(match args {
        [] => Op::Show { json: false },
        ["--json"] => Op::Show { json: true },
        ["wifi", "scan", w] => set(SystemChange::WifiScan(switch(w)?)),
        ["wifi", "join", ssid] => set(SystemChange::Join { ssid: ssid.to_string(), password: None, hidden: false }),
        ["wifi", "join", ssid, "--password-stdin"] => Op::JoinAsking { ssid: ssid.to_string(), hidden: false },
        ["wifi", "join", ssid, "--hidden"] => set(SystemChange::Join { ssid: ssid.to_string(), password: None, hidden: true }),
        ["wifi", "join", ssid, "--hidden", "--password-stdin"] => Op::JoinAsking { ssid: ssid.to_string(), hidden: true },
        ["wifi", "forget", ssid] => set(SystemChange::ForgetNetwork { ssid: ssid.to_string() }),
        ["wifi", w] => set(SystemChange::Wifi(switch(w)?)),
        ["bluetooth", "scan", w] => set(SystemChange::Discover(switch(w)?)),
        ["bluetooth", "pair", a] => set(SystemChange::Pair { address: a.to_string() }),
        ["bluetooth", "forget", a] => set(SystemChange::Forget { address: a.to_string() }),
        ["bluetooth", "connect", a] => set(SystemChange::Device { address: a.to_string(), connect: true }),
        ["bluetooth", "disconnect", a] => set(SystemChange::Device { address: a.to_string(), connect: false }),
        ["bluetooth", "confirm", w] => set(SystemChange::Confirm(match *w {
            "yes" => true,
            "no" => false,
            other => return Err(format!("yes or no, not {other}")),
        })),
        ["bluetooth", "name", name] => set(SystemChange::BluetoothSet(BluetoothSet::Name(name.to_string()))),
        ["bluetooth", "visible", w] => set(SystemChange::BluetoothSet(BluetoothSet::Visible(switch(w)?))),
        ["bluetooth", "auto", a, w] => set(SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: a.to_string(), on: switch(w)? })),
        ["bluetooth", "rescan"] => set(SystemChange::BluetoothSet(BluetoothSet::Rescan)),
        ["bluetooth", "reset"] => set(SystemChange::BluetoothSet(BluetoothSet::Reset)),
        ["bluetooth", "headset", a, what, w] => {
            let feature = match *what {
                "noise" => HeadsetSet::Noise(NoiseMode::by_word(w).ok_or_else(|| format!("off, anc, transparency or adaptive, not {w}"))?),
                "conversation" => HeadsetSet::Conversation(switch(w)?),
                "one-bud" => HeadsetSet::OneBud(switch(w)?),
                "mic" => HeadsetSet::Mic(match *w {
                    "auto" => MicSide::Auto,
                    "left" => MicSide::Left,
                    "right" => MicSide::Right,
                    other => return Err(format!("auto, left or right, not {other}")),
                }),
                other => return Err(format!("noise, conversation, one-bud or mic, not {other}")),
            };
            set(SystemChange::Headset { address: a.to_string(), set: feature })
        }
        ["bluetooth", w] => set(SystemChange::Bluetooth(switch(w)?)),
        ["mute", "toggle"] => set(SystemChange::ToggleMute),
        ["mute", w] => set(SystemChange::Muted(switch(w)?)),
        ["volume", "up"] => set(SystemChange::VolumeStep(5)),
        ["volume", "down"] => set(SystemChange::VolumeStep(-5)),
        ["volume", v] => set(SystemChange::Volume(percent(v)?.min(150))),
        ["stream", id, w] => {
            let id = id.parse().map_err(|_| format!("not a stream id: {id}"))?;
            set(match *w {
                "mute" => SystemChange::StreamMuted { id, muted: true },
                "unmute" => SystemChange::StreamMuted { id, muted: false },
                v => SystemChange::StreamVolume { id, volume: percent(v)?.min(150) },
            })
        }
        ["output", id] => set(SystemChange::Output(id.parse().map_err(|_| format!("not an output id: {id}"))?)),
        ["input", id] => set(SystemChange::Input(id.parse().map_err(|_| format!("not an input id: {id}"))?)),
        ["brightness", v] => set(SystemChange::Brightness(percent(v)?.min(100))),
        ["media", w] => set(SystemChange::Media(match *w {
            "play" => Playback::Play,
            "pause" => Playback::Pause,
            "toggle" => Playback::PlayPause,
            "stop" => Playback::Stop,
            "next" => Playback::Next,
            "previous" | "prev" => Playback::Previous,
            other => return Err(format!("play, pause, toggle, stop, next or previous, not {other}")),
        })),
        ["focus", w] => Op::Act(match *w {
            "work" => Request::SetFocus { on: true, mode: Some(FocusMode::Work) },
            "sleep" => Request::SetFocus { on: true, mode: Some(FocusMode::Sleep) },
            "personal" => Request::SetFocus { on: true, mode: Some(FocusMode::Personal) },
            w => Request::SetFocus { on: switch(w)?, mode: None },
        }),
        ["night", w] => Op::Act(Request::SetNight { on: switch(w)? }),
        _ => return Err(format!("usage: {USAGE}")),
    })
}

fn set(change: SystemChange) -> Op {
    Op::Act(Request::SetSystem { change })
}

/// `nova-ctl control [open|close] [KEY...]` as requests.
fn parse_control(args: &[&str]) -> Result<Vec<Request>, String> {
    let mut requests = Vec::new();
    let mut keys = args;
    match args.first() {
        Some(&"open") => requests.push(Request::Control { open: Some(true), key: None }),
        Some(&"close") => requests.push(Request::Control { open: Some(false), key: None }),
        _ => keys = args,
    }
    if !requests.is_empty() {
        keys = &args[1..];
    }
    for k in keys {
        let key = match *k {
            "up" => ControlKey::Up,
            "down" => ControlKey::Down,
            "left" => ControlKey::Left,
            "right" => ControlKey::Right,
            "enter" => ControlKey::Enter,
            "esc" | "escape" => ControlKey::Escape,
            other => return Err(format!("not a key of the control centre: {other}\nusage: {USAGE}")),
        };
        requests.push(Request::Control { open: None, key: Some(key) });
    }
    if requests.is_empty() {
        requests.push(Request::Control { open: Some(true), key: None });
    }
    Ok(requests)
}

fn connect() -> Result<Client, String> {
    let path = nova_ipc::socket_path();
    Client::connect_to(&path).map_err(|e| format!("the NovaOS compositor is not reachable at {} ({e})", path.display()))
}

pub fn control(args: &[&str]) -> Result<(), String> {
    let requests = parse_control(args)?;
    let mut c = connect()?;
    for r in &requests {
        c.act(r).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let op = parse(args)?;
    let mut c = connect()?;
    match op {
        Op::Show { json } => {
            let state = c.system().map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?);
            } else {
                print!("{}", describe(&state));
            }
        }
        Op::Act(request) => {
            let joins = matches!(&request, Request::SetSystem { change: SystemChange::Join { .. } });
            c.act(&request).map_err(|e| e.to_string())?;
            if joins {
                println!("joining; `nova-ctl system` tells how it goes");
            }
        }
        Op::JoinAsking { ssid, hidden } => {
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
            let password = Passphrase::new(line.trim_end_matches(['\r', '\n']).to_owned());
            line.clear();
            c.act(&Request::SetSystem { change: SystemChange::Join { ssid, password: Some(password), hidden } }).map_err(|e| e.to_string())?;
            println!("joining; `nova-ctl system` tells how it goes");
        }
    }
    Ok(())
}

fn part<T>(p: &Part<T>, show: impl Fn(&T) -> String) -> String {
    match p {
        Part::Ready(v) => show(v),
        Part::Missing => "— not on this computer".into(),
        Part::Unknown => "… not read".into(),
    }
}

fn on(on: bool, blocked: bool) -> &'static str {
    match (on, blocked) {
        (true, _) => "on",
        (false, true) => "off (hardware switch)",
        (false, false) => "off",
    }
}

fn battery(b: &Battery) -> String {
    let charge = match b.charge {
        Charge::Charging => ", charging",
        Charge::Discharging => "",
        Charge::Full => ", full",
        Charge::Unknown => "",
    };
    format!("{}% {}{charge}", b.percent, b.name)
}

/// An output or an input: `*47 HyperX QuadCast (USB)`, the star on the current one.
fn device(current: bool, id: u32, name: &str, kind: &str) -> String {
    let kind = if kind.is_empty() { String::new() } else { format!(" ({kind})") };
    format!("{}{id} {name}{kind}", if current { "*" } else { "" })
}

/// The state as lines, one per part.
fn describe(s: &SystemState) -> String {
    let rows = [
        ("wifi", part(&s.wifi, |w| format!("{}{}", on(w.on, w.blocked), w.network.as_deref().map(|n| format!(" · {n}")).unwrap_or_default()))),
        ("networks", s.wifi.ready().filter(|w| w.on).map_or(String::new(), |w| {
            let mut list: Vec<String> = w.networks.iter().map(|n| {
                let how = if n.known { "known".to_string() } else { format!("{:?}", n.security).to_lowercase() };
                format!("{}{} ({}%, {how})", if n.connected { "*" } else { "" }, n.ssid, n.signal)
            }).collect();
            if w.scanning {
                list.push("searching…".into());
            }
            list.join(", ")
        })),
        ("known", s.wifi.ready().filter(|w| w.on && !w.known.is_empty()).map_or(String::new(), |w| {
            w.known.iter().map(|k| format!("{}{}{}", k.ssid, if k.saved { " (saved)" } else { "" }, if k.nearby { "" } else { " — away" })).collect::<Vec<_>>().join(", ")
        })),
        ("joining", s.wifi.ready().and_then(|w| w.joining.as_ref()).map_or(String::new(), |j| match &j.step {
            JoinStep::Connecting => format!("{} · connecting", j.ssid),
            JoinStep::WrongPassword => format!("{} · wrong password", j.ssid),
            JoinStep::Failed { reason } => format!("{} · failed: {reason}", j.ssid),
        })),
        ("bluetooth", part(&s.bluetooth, |b| match (b.on, b.connected.as_slice()) {
            (true, []) => "on · no devices connected".into(),
            (true, devices) => format!("on · {}", devices.join(", ")),
            (false, _) => on(false, b.blocked).into(),
        })),
        // Only while there is something to tell.
        ("nearby", s.bluetooth.ready().filter(|b| b.discovering).map_or(String::new(), |b| {
            let found = match b.nearby.as_slice() {
                [] => "searching…".into(),
                found => found.iter().map(|d| {
                    let tell = [Some(d.address.clone()), Some(d.maker.clone()).filter(|m| !m.is_empty()), d.rssi.map(|r| format!("{r} dBm"))];
                    format!("{} ({})", d.label(), tell.into_iter().flatten().collect::<Vec<_>>().join(", "))
                }).collect::<Vec<_>>().join(", "),
            };
            let found = match b.nameless.iter().map(|n| u32::from(n.count)).sum::<u32>() {
                0 => found,
                n => format!("{found} · {n} nameless"),
            };
            match b.cabled.as_slice() {
                [] => found,
                cabled => format!("{found} · on a cable, not searchable: {}", cabled.join(", ")),
            }
        })),
        ("headsets", s.bluetooth.ready().map_or(String::new(), |b| {
            let told = b.devices.iter().filter(|d| d.connected).filter_map(|d| Some(format!("{} ({}): {}", d.name, d.address, headset(d.headset.as_ref()?))));
            told.collect::<Vec<_>>().join("; ")
        })),
        ("pairing", s.bluetooth.ready().and_then(|b| b.pairing.as_ref()).map_or(String::new(), |p| match &p.step {
            PairStep::Waiting => format!("{} · waiting", p.name),
            PairStep::Type { code, typed } => format!("{} · type {code} and Enter on it ({typed} typed)", p.name),
            PairStep::Confirm { code } => format!("{} · confirm code {code}", p.name),
            PairStep::Failed { reason } => format!("{} · failed: {reason}", p.name),
        })),
        ("sound", part(&s.sound, |v| format!("{}%{} · {}", v.volume, if v.muted { " muted" } else { "" }, v.output))),
        ("outputs", s.sound.ready().map_or(String::new(), |v| {
            v.outputs.iter().map(|o| device(o.current, o.id, &o.name, o.kind.label())).collect::<Vec<_>>().join(", ")
        })),
        ("inputs", s.sound.ready().map_or(String::new(), |v| {
            v.inputs.iter().map(|i| device(i.current, i.id, &i.name, i.kind.label())).collect::<Vec<_>>().join(", ")
        })),
        ("streams", s.sound.ready().map_or(String::new(), |v| {
            let note = |p: &nova_system::PlayStream| match (p.muted, p.ducked, p.too_quiet()) {
                (true, _, _) => " muted",
                (_, true, _) => " lowered by the voice",
                (_, _, true) => " suspiciously quiet",
                _ => "",
            };
            v.streams.iter().map(|p| format!("{} {} {}%{}", p.id, p.name, p.volume, note(p))).collect::<Vec<_>>().join(", ")
        })),
        ("brightness", part(&s.brightness, |b| format!("{}% · {}", b.percent, b.displays.join(", ")))),
        ("batteries", part(&s.batteries, |list| {
            if list.is_empty() { "none".into() } else { list.iter().map(battery).collect::<Vec<_>>().join("; ") }
        })),
        ("profile", part(&s.profile, |p| format!("{p:?}").to_lowercase())),
        ("draw", part(&s.draw, |d| d.watts.map_or("measured while the control centre is open".into(), |w| format!("{w} W (processor and graphics)")))),
        ("media", part(&s.media, |m| match (m.any(), m.artist.is_empty()) {
            (false, _) => "nothing plays".into(),
            (true, true) => format!("{} {} · {}", if m.playing { "▶" } else { "⏸" }, m.title, m.player),
            (true, false) => format!("{} {} — {} · {}", if m.playing { "▶" } else { "⏸" }, m.title, m.artist, m.player),
        })),
        ("removing", part(&s.packages, |p| match &p.removal {
            Some(r) => format!("{}{}", r.package, r.percent.map(|p| format!(" · {p}%")).unwrap_or_default()),
            None => "nothing".into(),
        })),
    ];
    rows.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k:<11} {v}\n")).collect()
}

/// A headset's features in a line: charges, where the buds are, the noise
/// mode among those offered, the switches.
fn headset(h: &Headset) -> String {
    let cell = |name: &str, c: Option<Cell>, worn: Option<Wear>| {
        let c = c?;
        let worn = worn.map_or("", |w| match w {
            Wear::InEar => " in ear",
            Wear::InCase => " in case",
            Wear::Out => " out",
        });
        Some(format!("{name} {}%{}{worn}", c.percent, if c.charging { " charging" } else { "" }))
    };
    let cells = [cell("headset", h.whole, None), cell("left", h.left, h.left_worn), cell("right", h.right, h.right_worn), cell("case", h.case, None)];
    let mut parts: Vec<String> = cells
        .into_iter()
        .flatten()
        .collect();
    if let Some(now) = h.noise {
        let offered: Vec<&str> = h.modes.iter().map(|m| m.word()).collect();
        parts.push(format!("noise {} (of {})", now.word(), offered.join(", ")));
    }
    let on = |b: bool| if b { "on" } else { "off" };
    parts.extend(h.conversation.map(|b| format!("conversation {}", on(b))));
    parts.extend(h.one_bud.map(|b| format!("one-bud {}", on(b))));
    parts.extend(h.mic.map(|m| format!("mic {}", format!("{m:?}").to_lowercase())));
    if !h.model.is_empty() {
        parts.push(format!("{} {} firmware {}", h.product, h.model, h.firmware));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::{AudioOutput, BatteryKind, Bluetooth, OutputKind, Sound, Wifi};

    #[test]
    fn command_lines_become_changes() {
        assert_eq!(parse(&[]), Ok(Op::Show { json: false }));
        assert_eq!(parse(&["--json"]), Ok(Op::Show { json: true }));
        assert_eq!(parse(&["wifi", "off"]), Ok(set(SystemChange::Wifi(false))));
        assert_eq!(parse(&["bluetooth", "on"]), Ok(set(SystemChange::Bluetooth(true))));
        assert_eq!(parse(&["volume", "40%"]), Ok(set(SystemChange::Volume(40))));
        assert_eq!(parse(&["volume", "200"]), Ok(set(SystemChange::Volume(150))));
        assert_eq!(parse(&["brightness", "120"]), Ok(set(SystemChange::Brightness(100))));
        assert_eq!(parse(&["mute", "on"]), Ok(set(SystemChange::Muted(true))));
        assert_eq!(parse(&["mute", "toggle"]), Ok(set(SystemChange::ToggleMute)));
        assert_eq!(parse(&["volume", "down"]), Ok(set(SystemChange::VolumeStep(-5))));
        assert_eq!(parse(&["media", "toggle"]), Ok(set(SystemChange::Media(Playback::PlayPause))));
        assert_eq!(parse(&["media", "prev"]), Ok(set(SystemChange::Media(Playback::Previous))));
        assert!(parse(&["media", "louder"]).is_err());
        assert_eq!(parse(&["output", "61"]), Ok(set(SystemChange::Output(61))));
        assert_eq!(parse(&["input", "76"]), Ok(set(SystemChange::Input(76))));
        assert!(parse(&["input", "airpods"]).is_err());
        assert!(parse(&["output", "hdmi"]).is_err());
        assert_eq!(parse(&["stream", "90", "100"]), Ok(set(SystemChange::StreamVolume { id: 90, volume: 100 })));
        assert_eq!(parse(&["stream", "90", "mute"]), Ok(set(SystemChange::StreamMuted { id: 90, muted: true })));
        assert!(parse(&["stream", "chrome", "100"]).is_err());
        assert_eq!(parse(&["focus", "on"]), Ok(Op::Act(Request::SetFocus { on: true, mode: None })));
        assert_eq!(parse(&["focus", "work"]), Ok(Op::Act(Request::SetFocus { on: true, mode: Some(FocusMode::Work) })));
        assert_eq!(parse(&["night", "off"]), Ok(Op::Act(Request::SetNight { on: false })));
        assert_eq!(parse(&["bluetooth", "scan", "on"]), Ok(set(SystemChange::Discover(true))));
        assert_eq!(parse(&["bluetooth", "pair", "AA:BB"]), Ok(set(SystemChange::Pair { address: "AA:BB".into() })));
        assert_eq!(parse(&["bluetooth", "confirm", "no"]), Ok(set(SystemChange::Confirm(false))));
        assert_eq!(parse(&["bluetooth", "visible", "on"]), Ok(set(SystemChange::BluetoothSet(BluetoothSet::Visible(true)))));
        assert_eq!(parse(&["bluetooth", "auto", "AA", "off"]), Ok(set(SystemChange::BluetoothSet(BluetoothSet::AutoConnect { address: "AA".into(), on: false }))));
        assert_eq!(parse(&["bluetooth", "reset"]), Ok(set(SystemChange::BluetoothSet(BluetoothSet::Reset))));
        assert!(parse(&["bluetooth", "confirm", "maybe"]).is_err());
        let hs = |set| Ok(self::set(SystemChange::Headset { address: "2C".into(), set }));
        assert_eq!(parse(&["bluetooth", "headset", "2C", "noise", "transparency"]), hs(HeadsetSet::Noise(NoiseMode::Transparency)));
        assert_eq!(parse(&["bluetooth", "headset", "2C", "conversation", "off"]), hs(HeadsetSet::Conversation(false)));
        assert_eq!(parse(&["bluetooth", "headset", "2C", "mic", "left"]), hs(HeadsetSet::Mic(MicSide::Left)));
        assert!(parse(&["bluetooth", "headset", "2C", "noise", "loud"]).is_err());
        assert!(parse(&["wifi", "maybe"]).is_err());
        assert_eq!(parse(&["wifi", "scan", "on"]), Ok(set(SystemChange::WifiScan(true))));
        assert_eq!(parse(&["wifi", "join", "Дом"]), Ok(set(SystemChange::Join { ssid: "Дом".into(), password: None, hidden: false })));
        assert_eq!(parse(&["wifi", "join", "Дом", "--password-stdin"]), Ok(Op::JoinAsking { ssid: "Дом".into(), hidden: false }));
        assert_eq!(parse(&["wifi", "join", "lab", "--hidden", "--password-stdin"]), Ok(Op::JoinAsking { ssid: "lab".into(), hidden: true }));
        assert_eq!(parse(&["wifi", "forget", "Дом"]), Ok(set(SystemChange::ForgetNetwork { ssid: "Дом".into() })));
        assert!(parse(&["volume", "loud"]).is_err());
        assert!(parse(&["radio"]).is_err());
    }

    #[test]
    fn the_control_centre_opens_and_takes_keys() {
        let key = |k| Request::Control { open: None, key: Some(k) };
        assert_eq!(parse_control(&[]), Ok(vec![Request::Control { open: Some(true), key: None }]));
        assert_eq!(parse_control(&["close"]), Ok(vec![Request::Control { open: Some(false), key: None }]));
        assert_eq!(
            parse_control(&["open", "down", "right", "enter"]),
            Ok(vec![Request::Control { open: Some(true), key: None }, key(ControlKey::Down), key(ControlKey::Right), key(ControlKey::Enter)])
        );
        assert_eq!(parse_control(&["esc"]), Ok(vec![key(ControlKey::Escape)]));
        assert!(parse_control(&["tab"]).is_err());
    }

    #[test]
    fn the_state_reads_as_lines() {
        let state = SystemState {
            wifi: Part::Ready(Wifi { on: true, blocked: false, network: Some("DemoNet".into()), ..Default::default() }),
            bluetooth: Part::Ready(Bluetooth {
                on: true,
                discovering: true,
                nearby: vec![nova_system::Device { address: "AA".into(), name: "Magic Keyboard".into(), ..Default::default() }],
                devices: vec![nova_system::Device {
                    address: "2C".into(),
                    name: "AirPods".into(),
                    connected: true,
                    headset: Some(Headset {
                        left: Some(Cell { percent: 96, charging: false }),
                        left_worn: Some(Wear::InEar),
                        case: Some(Cell { percent: 50, charging: true }),
                        noise: Some(NoiseMode::Cancel),
                        modes: vec![NoiseMode::Transparency, NoiseMode::Cancel],
                        conversation: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            sound: Part::Ready(Sound {
                volume: 40,
                muted: true,
                output: "HyperX QuadCast".into(),
                outputs: vec![
                    AudioOutput { id: 47, name: "HyperX QuadCast".into(), kind: OutputKind::Usb, current: true },
                    AudioOutput { id: 61, name: "U28E590".into(), kind: OutputKind::Hdmi, current: false },
                ],
                streams: vec![nova_system::PlayStream { id: 90, name: "Google Chrome".into(), volume: 20, ..Default::default() }],
                ..Default::default()
            }),
            brightness: Part::Missing,
            batteries: Part::Ready(vec![Battery { name: "Magic Keyboard".into(), kind: BatteryKind::Keyboard, percent: 100, charge: Charge::Full, ..Default::default() }]),
            profile: Part::Missing,
            draw: Part::Ready(nova_system::Draw { watts: Some(28) }),
            packages: Part::Ready(nova_system::Packages {
                removal: Some(nova_system::Removal { package: nova_system::Package::new(nova_system::Origin::Apt, "xterm"), percent: Some(40) }),
            }),
            media: Part::Ready(nova_system::Media { player: "Chrome".into(), title: "Inner Motion".into(), artist: "Tlhompho Matlebyane".into(), playing: true }),
        };
        assert_eq!(
            describe(&state),
            "wifi        on · DemoNet\nbluetooth   on · no devices connected\nnearby      Magic Keyboard (AA)\nheadsets    AirPods (2C): left 96% in ear · case 50% charging · noise anc (of transparency, anc) · conversation on\nsound       40% muted · HyperX QuadCast\noutputs     *47 HyperX QuadCast (USB), 61 U28E590 (HDMI)\nstreams     90 Google Chrome 20% suspiciously quiet\nbrightness  — not on this computer\nbatteries   100% Magic Keyboard, full\nprofile     — not on this computer\ndraw        28 W (processor and graphics)\nmedia       ▶ Inner Motion — Tlhompho Matlebyane · Chrome\nremoving    apt xterm · 40%\n"
        );
    }

    #[test]
    fn the_inputs_line_stars_the_microphone_recording_now() {
        use nova_system::{AudioInput, InputKind, Sound};
        let input = |id, name: &str, kind, current| AudioInput { id, name: name.into(), kind, current };
        let sound = Sound { inputs: vec![input(57, "HyperX QuadCast", InputKind::Usb, true), input(76, "AirPods Pro", InputKind::Bluetooth, false)], ..Default::default() };
        let state = SystemState { sound: Part::Ready(sound), ..Default::default() };
        let text = describe(&state);
        assert!(text.contains("inputs      *57 HyperX QuadCast (USB), 76 AirPods Pro (Bluetooth)\n"), "{text}");
        assert!(!describe(&SystemState::default()).contains("inputs"), "no sound known: no line");
    }
}
