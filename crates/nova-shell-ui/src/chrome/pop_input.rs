// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The inputs on the top bar's Звук popover, as the Option-click sound menu
//! of macOS lists them under its outputs: a «Вход» group of the microphones
//! the Помощник and every other program record from, and — when a Bluetooth
//! headset's is among them — what choosing it costs, said plainly.

use super::pop::{pp, PopKind, Row};
use super::*;
use nova_paint::wrap;
use nova_system::{audio_input::BLUETOOTH_NOTE, InputKind, SystemState};

/// The note's lines at most, each this high, and the room over and under them.
const NOTE_LINES: usize = 3;
const NOTE_LINE: f32 = 16.0;
const NOTE_PAD: f32 = 6.0;
/// The note's text: 12 px of the second ink.
const NOTE_SIZE: f32 = 12.0;

/// An input's icon: a headset's, else a microphone.
fn icon(kind: InputKind) -> Icon {
    if kind == InputKind::Bluetooth { Icon::Headset } else { Icon::Mic }
}

/// The inputs' rows on popover `kind` (Звук's only); the current one is ticked and does nothing.
pub(super) fn rows(kind: PopKind, s: &SystemState) -> Vec<Row> {
    let Some(sound) = s.sound.ready().filter(|_| kind == PopKind::Sound) else { return Vec::new() };
    sound
        .inputs
        .iter()
        .map(|i| {
            let action = if i.current { Action::Noop } else { Action::System(SystemChange::Input(i.id)) };
            Row { cur: i.current, ..Row::new(icon(i.kind), &i.name, i.kind.label(), action) }
        })
        .collect()
}

/// How many of `outputs` output rows and of the inputs show: together no
/// more than [`pp::ROWS`] (more would leave a laptop's screen), the inputs
/// keeping up to half of them.
pub(super) fn split(outputs: usize, kind: PopKind, s: &SystemState) -> (usize, usize) {
    let inputs = if kind == PopKind::Sound { s.sound.ready().map_or(0, |v| v.inputs.len()) } else { 0 };
    let out = outputs.min(pp::ROWS - inputs.min(pp::ROWS / 2));
    (out, inputs.min(pp::ROWS - out))
}

fn noted(s: &SystemState) -> bool {
    s.sound.ready().is_some_and(|v| v.bluetooth_input())
}

/// The note's lines `w` wide; the ink does not change how wide they are.
fn lines(w: f32, m: &mut dyn Measure) -> Vec<String> {
    let st = TextStyle { size: NOTE_SIZE, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
    wrap::lines(BLUETOOTH_NOTE, w - 20.0, NOTE_LINES, &st, m).lines
}

/// The height of the note under the inputs `w` wide: none without a Bluetooth microphone.
pub(super) fn note_height(s: &SystemState, w: f32, m: &mut dyn Measure) -> f32 {
    if !noted(s) {
        return 0.0;
    }
    2.0 * NOTE_PAD + lines(w, m).len() as f32 * NOTE_LINE
}

/// The note from `y`; its height.
pub(super) fn note(c: &mut Ctx, (x, y, w): (f32, f32, f32), s: &SystemState, m: &mut dyn Measure) -> f32 {
    if !noted(s) {
        return 0.0;
    }
    let st = c.ts(NOTE_SIZE, 400, c.text2());
    let lines = lines(w, m);
    let h = 2.0 * NOTE_PAD + lines.len() as f32 * NOTE_LINE;
    for (i, line) in lines.into_iter().enumerate() {
        c.text((x + 10.0, y + NOTE_PAD + i as f32 * NOTE_LINE + (NOTE_LINE - NOTE_SIZE * 1.3) / 2.0), line, st);
    }
    c.names.push((RectF::new(x, y, w, h), BLUETOOTH_NOTE.to_string()));
    h
}

#[cfg(test)]
mod tests {
    use super::super::pop::{pop_items, pop_rect, PopItem, PopView};
    use super::super::testkit::*;
    use super::*;
    use nova_system::{AudioInput, AudioOutput, OutputKind, Part, Sound};

    fn system(inputs: Vec<AudioInput>) -> SystemState {
        let outputs = vec![
            AudioOutput { id: 79, name: "HyperX QuadCast".into(), kind: OutputKind::Usb, current: true },
            AudioOutput { id: 42, name: "AirPods Pro".into(), kind: OutputKind::Bluetooth, current: false },
        ];
        SystemState { sound: Part::Ready(Sound { volume: 50, output: "HyperX QuadCast".into(), outputs, inputs, ..Default::default() }), ..Default::default() }
    }

    fn mics() -> Vec<AudioInput> {
        vec![
            AudioInput { id: 57, name: "HyperX QuadCast".into(), kind: InputKind::Usb, current: true },
            AudioInput { id: 76, name: "AirPods Pro".into(), kind: InputKind::Bluetooth, current: false },
        ]
    }

    fn view(s: &SystemState) -> PopView<'_> {
        PopView { kind: PopKind::Sound, system: s, agents: AgentsPop::default(), music: None, ring: None, sliding: false }
    }

    #[test]
    fn the_inputs_follow_the_outputs_and_bluetooth_says_what_it_costs() {
        let t = theme();
        let s = system(mics());
        let scene = build(&ShellInput { pop: Some(view(&s)), ..input(&t, &[]) }, &mut Mono);
        let texts = texts(&scene);
        for want in ["Выход", "Вход", "USB", "Bluetooth"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Микрофон Bluetooth")), "the note: {texts:?}");
        let (outs, ins) = (plate(&scene, "pop-group").unwrap(), plate(&scene, "pop-in-group").unwrap());
        assert!(ins.y > outs.y + outs.h, "the inputs under the outputs");
        let airpods = plate(&scene, "pop-in-row-1-pic").unwrap();
        assert_eq!(scene.hit_test(airpods.x + 150.0, airpods.y + 10.0), Some(&Action::System(SystemChange::Input(76))));
        let pop = plate(&scene, "pop").unwrap();
        assert_eq!(pop, pop_rect(&input(&t, &[]), &view(&s), &mut Mono), "drawn where it was measured");
        assert!(pop.y + pop.h > ins.y + ins.h + 2.0 * NOTE_LINE, "tall enough for the note");
        assert_eq!(pop_items(&view(&s)).last(), Some(&PopItem::Act(Action::System(SystemChange::Input(76)))), "the keyboard reaches the inputs last");
    }

    #[test]
    fn no_inputs_no_group_and_the_rows_share_the_room() {
        let t = theme();
        let s = system(Vec::new());
        let scene = build(&ShellInput { pop: Some(view(&s)), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&scene, "pop-in-group").is_none() && !texts(&scene).contains(&"Вход"), "an older service tells no inputs");
        let usb = vec![AudioInput { id: 57, name: "HyperX QuadCast".into(), kind: InputKind::Usb, current: true }];
        let scene = build(&ShellInput { pop: Some(view(&system(usb))), ..input(&t, &[]) }, &mut Mono);
        assert!(!texts(&scene).iter().any(|t| t.starts_with("Микрофон Bluetooth")), "no Bluetooth microphone: no note");
        let s = system(mics());
        assert_eq!(split(2, PopKind::Sound, &s), (2, 2));
        assert_eq!(split(12, PopKind::Sound, &s), (6, 2), "the outputs give way");
        let many = system((0..10).map(|id| AudioInput { id, ..Default::default() }).collect());
        assert_eq!(split(12, PopKind::Sound, &many), (4, 4), "half each at most");
        assert_eq!(split(3, PopKind::Wifi, &s), (3, 0), "Wi‑Fi has none");
    }
}
