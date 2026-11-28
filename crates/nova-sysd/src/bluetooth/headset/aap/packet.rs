// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Apple's accessory protocol (AAP) in bytes, pure: the packets NovaOS sends
//! to AirPods, what the ones they send mean, and what all of them told so far
//! ([`Reading`]) as NovaOS's [`Headset`]. Facts of the format are from the
//! LibrePods project's notes (docs/AAP Definitions.md, control_commands.md)
//! and were checked against AirPods Pro 2 (A2698, firmware 6807); the code
//! is NovaOS's own.

use nova_system::{Cell, Headset, HeadsetSet, MicSide, NoiseMode, Wear};
use std::collections::BTreeMap;

/// Opens the session: the AirPods answer with [`Packet::Hello`].
pub const HANDSHAKE: [u8; 16] = [0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00, 0, 0, 0, 0, 0, 0, 0, 0];
/// Turns on what macOS turns on (Adaptive mode, conversation awareness while
/// music plays); without it Adaptive comes back as noise cancellation. The
/// byte is macOS 15's (LibrePods' own code sends 0xD7).
pub const FEATURES: [u8; 14] = [0x04, 0x00, 0x04, 0x00, 0x4d, 0x00, 0xff, 0, 0, 0, 0, 0, 0, 0];
/// Asks for every notification: then the AirPods tell their state by themselves.
pub const NOTIFY: [u8; 10] = [0x04, 0x00, 0x04, 0x00, 0x0f, 0x00, 0xff, 0xff, 0xff, 0xff];

/// Every packet after the handshake starts so, then a little-endian opcode.
const HEAD: [u8; 4] = [0x04, 0x00, 0x04, 0x00];
const OP_BATTERY: u8 = 0x04;
const OP_EAR: u8 = 0x06;
const OP_CONTROL: u8 = 0x09;
const OP_INFO: u8 = 0x1d;

/// Control settings (`04 00 04 00 09 00 [id] [d1] [d2] [d3] [d4]`).
const MIC: u8 = 0x01;
const NOISE: u8 = 0x0d;
const ONE_BUD: u8 = 0x1b;
const CONVERSATION: u8 = 0x28;
/// The strength of Adaptive (0–100): only a headset with Adaptive tells it.
const ADAPTIVE_LEVEL: u8 = 0x2e;
/// Whether «Off» is among the noise modes (1 yes, 2 no).
const ALLOW_OFF: u8 = 0x34;

/// Battery components.
const WHOLE: u8 = 0x01;
const RIGHT: u8 = 0x02;
const LEFT: u8 = 0x04;
const CASE: u8 = 0x08;

/// What a packet from the AirPods says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    /// The handshake was taken.
    Hello,
    /// (component, percent, status) for each part.
    Battery(Vec<(u8, u8, u8)>),
    /// Where the primary bud is, then the other: 0 in the ear, 1 out, 2 in the case.
    Ear(u8, u8),
    /// A control setting: id and its first byte.
    Control(u8, u8),
    /// Strings: name, model number, maker, serial, firmware…
    Info(Vec<String>),
    Other,
}

pub fn parse(b: &[u8]) -> Packet {
    if b.starts_with(&[0x01, 0x00, 0x04, 0x00]) {
        return Packet::Hello;
    }
    if b.len() < 6 || b[..4] != HEAD || b[5] != 0 {
        return Packet::Other;
    }
    let body = &b[6..];
    match b[4] {
        OP_BATTERY => {
            let Some((&n, parts)) = body.split_first() else { return Packet::Other };
            if !(1..=4).contains(&n) || parts.len() < 5 * usize::from(n) {
                return Packet::Other;
            }
            Packet::Battery(parts.as_chunks::<5>().0.iter().take(n.into()).map(|p| (p[0], p[2], p[3])).collect())
        }
        OP_EAR if body.len() >= 2 => Packet::Ear(body[0], body[1]),
        OP_CONTROL if body.len() >= 2 => Packet::Control(body[0], body[1]),
        // Five bytes of its own, then strings ending in zero.
        OP_INFO if body.len() > 5 => Packet::Info(body[5..].split(|&c| c == 0).map(|s| String::from_utf8_lossy(s).into_owned()).collect()),
        _ => Packet::Other,
    }
}

/// The packet that asks for `set`.
pub fn set(set: HeadsetSet) -> Option<[u8; 11]> {
    let (id, value) = match set {
        HeadsetSet::Noise(mode) => (NOISE, match mode {
            NoiseMode::Off => 1,
            NoiseMode::Cancel => 2,
            NoiseMode::Transparency => 3,
            NoiseMode::Adaptive => 4,
            NoiseMode::Unknown => return None,
        }),
        HeadsetSet::Conversation(on) => (CONVERSATION, yes(on)),
        HeadsetSet::OneBud(on) => (ONE_BUD, yes(on)),
        HeadsetSet::Mic(side) => (MIC, match side {
            MicSide::Auto => 0,
            MicSide::Right => 1,
            MicSide::Left => 2,
        }),
    };
    Some([0x04, 0x00, 0x04, 0x00, OP_CONTROL, 0x00, id, value, 0, 0, 0])
}

/// On is 1, off 2.
fn yes(on: bool) -> u8 {
    if on { 1 } else { 2 }
}

fn told_yes(v: u8) -> Option<bool> {
    match v {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// What the AirPods told so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    battery: Vec<(u8, u8, u8)>,
    ear: Option<(u8, u8)>,
    controls: BTreeMap<u8, u8>,
    info: Vec<String>,
}

impl Reading {
    /// Takes in a packet; true when it changed what is known.
    pub fn take(&mut self, p: Packet) -> bool {
        let before = self.clone();
        match p {
            Packet::Battery(parts) => self.battery = parts,
            Packet::Ear(a, b) => self.ear = Some((a, b)),
            Packet::Control(id, v) => {
                self.controls.insert(id, v);
            }
            Packet::Info(strings) => self.info = strings,
            Packet::Hello | Packet::Other => {}
        }
        *self != before
    }

    /// What it told, as NovaOS shows it; `None` before it told anything.
    pub fn headset(&self) -> Option<Headset> {
        if self.battery.is_empty() && self.controls.is_empty() && self.info.is_empty() {
            return None;
        }
        let info = |i: usize| self.info.get(i).cloned().unwrap_or_default();
        // «90.3431000025000000.6807»: the build is the last part.
        let firmware = info(4).rsplit('.').next().unwrap_or_default().to_owned();
        let cell = |part: u8| self.battery.iter().find(|b| b.0 == part).and_then(|&(_, percent, status)| match status {
            // Not linked to the other bud (in the case far off, or lost).
            4 => None,
            _ => Some(Cell { percent: percent.min(100), charging: status == 1 }),
        });
        let (left, right) = (cell(LEFT), cell(RIGHT));
        // The battery names the primary bud first; the ear packet tells the primary first too.
        let primary = self.battery.iter().map(|b| b.0).find(|&c| c == LEFT || c == RIGHT);
        let wear = |v: u8| match v {
            0 => Some(Wear::InEar),
            1 => Some(Wear::Out),
            2 => Some(Wear::InCase),
            _ => None,
        };
        let (left_worn, right_worn) = match (primary, self.ear) {
            (Some(LEFT), Some((a, b))) => (wear(a), wear(b)),
            (Some(RIGHT), Some((a, b))) => (wear(b), wear(a)),
            _ => (None, None),
        };
        let control = |id| self.controls.get(&id).copied();
        let noise = control(NOISE).map(|v| match v {
            1 => NoiseMode::Off,
            2 => NoiseMode::Cancel,
            3 => NoiseMode::Transparency,
            4 => NoiseMode::Adaptive,
            _ => NoiseMode::Unknown,
        });
        Some(Headset {
            product: info(0),
            model: info(1),
            firmware,
            left,
            right,
            case: cell(CASE),
            whole: cell(WHOLE),
            left_worn: left.and(left_worn),
            right_worn: right.and(right_worn),
            noise,
            modes: noise.map(|now| self.modes(now)).unwrap_or_default(),
            conversation: control(CONVERSATION).and_then(told_yes),
            mic: control(MIC).and_then(|v| match v {
                0 => Some(MicSide::Auto),
                1 => Some(MicSide::Right),
                2 => Some(MicSide::Left),
                _ => None,
            }),
            one_bud: control(ONE_BUD).and_then(told_yes),
        })
    }

    /// The noise modes to offer, as macOS orders them: Adaptive only where
    /// the headset tells its strength (or is in it); «Off» where it allows it
    /// — a headset without Adaptive always does — or is off now.
    fn modes(&self, now: NoiseMode) -> Vec<NoiseMode> {
        let adaptive = self.controls.contains_key(&ADAPTIVE_LEVEL) || now == NoiseMode::Adaptive;
        let off = match self.controls.get(&ALLOW_OFF) {
            Some(&v) => v == 1,
            None => !adaptive,
        } || now == NoiseMode::Off;
        let all = [(NoiseMode::Off, off), (NoiseMode::Transparency, true), (NoiseMode::Adaptive, adaptive), (NoiseMode::Cancel, true)];
        all.into_iter().filter(|(_, offered)| *offered).map(|(m, _)| m).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Example AirPods Pro 2 (A2698) packet sequence with synthetic device identifiers.
    fn live() -> Reading {
        let mut r = Reading::default();
        let info = "040004001d0002df000400416972506f64732050726f004132363938004170706c6520496e632e0044454d4f3031303030300039302e44454d4f303230303030303030303030302e3638303700";
        for p in [
            info, "0400040009000d02000000", "0400040009002801000000", "0400040009002e32000000", "0400040009001b02000000",
            "0400040009002501000000", "04000400630005000101323232", "04000400040003020164020104016002010801000401", "0400040006000000",
        ] {
            r.take(parse(&hex(p)));
        }
        r
    }

    #[test]
    fn packets_read_as_they_were_heard() {
        assert_eq!(parse(&hex("010004000000010003000000000000000000")), Packet::Hello);
        assert_eq!(parse(&hex("04000400 0400 03 020164 0201 040161 0201 080100 0401")), Packet::Battery(vec![(2, 100, 2), (4, 97, 2), (8, 0, 4)]));
        assert_eq!(parse(&hex("0400040006000201")), Packet::Ear(2, 1));
        assert_eq!(parse(&hex("0400040009000d02000000")), Packet::Control(0x0d, 2));
        assert_eq!(parse(&hex("04000400 0400 03 0201")), Packet::Other, "cut short");
        assert_eq!(parse(&hex("0400")), Packet::Other);
        let Packet::Info(strings) = parse(&hex("040004001d0002df00040041697200413236393800")) else { panic!() };
        assert_eq!(strings[..2], ["Air".to_string(), "A2698".to_string()]);
    }

    #[test]
    fn the_live_airpods_as_novaos_shows_them() {
        let h = live().headset().unwrap();
        assert_eq!((h.product.as_str(), h.model.as_str(), h.firmware.as_str()), ("AirPods Pro", "A2698", "6807"));
        assert_eq!(h.right, Some(Cell { percent: 100, charging: false }));
        assert_eq!(h.left, Some(Cell { percent: 96, charging: false }));
        assert_eq!((h.case, h.whole), (None, None), "the case was not linked");
        assert_eq!((h.left_worn, h.right_worn), (Some(Wear::InEar), Some(Wear::InEar)));
        assert_eq!(h.noise, Some(NoiseMode::Cancel));
        assert_eq!(h.modes, [NoiseMode::Transparency, NoiseMode::Adaptive, NoiseMode::Cancel], "Adaptive told, «Off» not allowed");
        assert_eq!((h.conversation, h.one_bud, h.mic), (Some(true), Some(false), None), "no microphone setting was told");
    }

    #[test]
    fn the_primary_bud_says_which_ear_is_which() {
        let mut r = live();
        // The right bud first (primary) and out of the ear, the left in its case charging.
        assert!(r.take(parse(&hex("04000400 0400 03 020150 0201 040120 0101 080155 0101"))));
        assert!(r.take(parse(&hex("0400040006000102"))));
        let h = r.headset().unwrap();
        assert_eq!((h.right_worn, h.left_worn), (Some(Wear::Out), Some(Wear::InCase)));
        assert_eq!((h.left, h.case), (Some(Cell { percent: 32, charging: true }), Some(Cell { percent: 85, charging: true })));
        r.take(parse(&hex("04000400 0400 02 040120 0101 020150 0201")));
        let h = r.headset().unwrap();
        assert_eq!((h.left_worn, h.right_worn), (Some(Wear::Out), Some(Wear::InCase)), "the left one primary now");
        assert!(!r.take(parse(&hex("04000400 0400 02 040120 0101 020150 0201"))), "the same again changes nothing");
    }

    #[test]
    fn modes_offered_follow_what_it_told() {
        let mut r = Reading::default();
        assert_eq!(r.headset(), None, "nothing told yet");
        r.take(Packet::Control(NOISE, 3));
        assert_eq!(r.headset().unwrap().modes, [NoiseMode::Off, NoiseMode::Transparency, NoiseMode::Cancel], "no Adaptive: «Off» as ever");
        r.take(Packet::Control(ADAPTIVE_LEVEL, 50));
        r.take(Packet::Control(ALLOW_OFF, 1));
        assert_eq!(r.headset().unwrap().modes.len(), 4);
        r.take(Packet::Control(ALLOW_OFF, 2));
        r.take(Packet::Control(NOISE, 1));
        assert!(r.headset().unwrap().modes.contains(&NoiseMode::Off), "off now: shown, so it can be left");
        r.take(Packet::Control(MIC, 2));
        assert_eq!(r.headset().unwrap().mic, Some(MicSide::Left));
    }

    #[test]
    fn changes_are_the_control_packets() {
        assert_eq!(set(HeadsetSet::Noise(NoiseMode::Transparency)).unwrap().to_vec(), hex("0400040009000d03000000"));
        assert_eq!(set(HeadsetSet::Noise(NoiseMode::Adaptive)).unwrap().to_vec(), hex("0400040009000d04000000"));
        assert_eq!(set(HeadsetSet::Conversation(false)).unwrap().to_vec(), hex("0400040009002802000000"));
        assert_eq!(set(HeadsetSet::OneBud(true)).unwrap().to_vec(), hex("0400040009001b01000000"));
        assert_eq!(set(HeadsetSet::Mic(MicSide::Right)).unwrap().to_vec(), hex("0400040009000101000000"));
        assert_eq!(set(HeadsetSet::Noise(NoiseMode::Unknown)), None);
        // What the AirPods tell back is the same packet.
        assert_eq!(parse(&set(HeadsetSet::Conversation(true)).unwrap()), Packet::Control(CONVERSATION, 1));
    }
}
