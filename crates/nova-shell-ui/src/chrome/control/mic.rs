// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Звук's two sides, as the Sound pane of macOS: «Выход | Вход» in the
//! sheet's head, the outputs on one side ([`ControlSheet::Sound`]) and the
//! inputs — the microphones the Помощник and every other program record from
//! — on the other ([`ControlSheet::Mic`]). A Bluetooth headset's microphone
//! comes with what it costs: while it records, the headset plays in its
//! headset mode (Bluetooth Classic's HFP), lower than music quality.

use super::sheets::Row;
use super::*;
use nova_paint::{wrap, Tint};
use nova_system::{audio_input::BLUETOOTH_NOTE, InputKind};

/// The sides' labels, in the head's order.
const SIDES: [(&str, ControlSheet); 2] = [("Выход", ControlSheet::Sound), ("Вход", ControlSheet::Mic)];
/// The note under the inputs: its lines at most, each this high, and the gap over them.
const NOTE_LINES: usize = 2;
const NOTE_LINE: f32 = 16.0;
const NOTE_GAP: f32 = 8.0;

/// A sheet with the two sides, while sound is known.
fn sided(kind: ControlSheet, view: &ControlView) -> bool {
    matches!(kind, ControlSheet::Sound | ControlSheet::Mic) && view.system.sound.ready().is_some()
}

/// What the head's switch between the sides does on `kind`: opens the other side.
pub(super) fn side_item(kind: ControlSheet, view: &ControlView) -> Option<Action> {
    let other = if kind == ControlSheet::Sound { ControlSheet::Mic } else { ControlSheet::Sound };
    sided(kind, view).then_some(Action::OpenSheet(other))
}

/// An input's icon: a headset's, else a microphone.
fn input_icon(kind: InputKind) -> Icon {
    if kind == InputKind::Bluetooth { Icon::Headset } else { Icon::Mic }
}

/// The inputs' rows; the current one is ticked and does nothing.
pub(super) fn rows(view: &ControlView) -> Vec<Row> {
    match view.system.sound.ready() {
        Some(s) if !s.inputs.is_empty() => s
            .inputs
            .iter()
            .map(|i| {
                let action = if i.current { Action::Noop } else { Action::System(SystemChange::Input(i.id)) };
                Row { right: i.kind.label().into(), sel: i.current, ..Row::new(input_icon(i.kind), &i.name, action) }
            })
            .collect(),
        Some(_) => vec![Row { dim: true, ..Row::new(Icon::Mic, "Нет устройств ввода", Action::Noop) }],
        None => vec![Row { dim: true, ..Row::new(Icon::Mic, "Недоступно", Action::Noop) }],
    }
}

/// The note shows: a Bluetooth microphone is among the inputs.
fn noted(view: &ControlView) -> bool {
    view.system.sound.ready().is_some_and(|s| s.bluetooth_input())
}

/// How many input rows fit: the note takes one row's room.
pub(super) fn room(view: &ControlView) -> usize {
    if noted(view) { 4 } else { 5 }
}

/// The height the note takes under the rows.
pub(super) fn note_height(view: &ControlView) -> f32 {
    if noted(view) { NOTE_GAP + NOTE_LINES as f32 * NOTE_LINE } else { 0.0 }
}

/// «Выход | Вход» in the middle of the head at `mid`, between `x` and
/// `x + w`; the other side's rect, for the keyboard ring.
pub(super) fn sides(c: &mut Ctx, (x, mid, w): (f32, f32, f32), kind: ControlSheet, view: &ControlView, m: &mut dyn Measure) -> Option<(RectF, f32)> {
    let action = side_item(kind, view)?;
    let items: Vec<(&str, bool)> = SIDES.iter().map(|(label, k)| (*label, *k == kind)).collect();
    let width = c.segments_width(&items, m);
    let other = SIDES.iter().position(|(_, k)| *k != kind).unwrap_or(0);
    let input = c.input;
    let hovered = |r: RectF, i: usize| i == other && input.hover.is_some_and(|h| h.rect == r && h.action == action);
    let rects = c.segments("cc-sound-side", x + (w - width) / 2.0, mid, width, &items, Tint::Clear, false, &hovered, m);
    let rect = *rects.get(other)?;
    c.hits.push(Hit { rect, action });
    c.names.push((rect, SIDES[other].0.to_string()));
    for (r, (label, k)) in rects.iter().zip(SIDES) {
        if k == kind {
            c.names.push((*r, label.to_string()));
            c.checks.push((*r, true));
        }
    }
    Some((rect, rect.h / 2.0))
}

/// The note on a Bluetooth microphone from `y`, at `alpha` as far as the sheet `clip` reaches it.
pub(super) fn note(c: &mut Ctx, (x, y, w): (f32, f32, f32), view: &ControlView, (alpha, clip): (f32, RectF), m: &mut dyn Measure) {
    if !noted(view) {
        return;
    }
    let r = RectF::new(x, y, w, note_height(view));
    c.prims.push(Prim::Opacity(alpha * motion::coverage(r, clip)));
    let st = c.ts(12.0, 400, c.text2());
    let lines = wrap::lines(BLUETOOTH_NOTE, w - 20.0, NOTE_LINES, &st, m).lines;
    for (i, line) in lines.into_iter().enumerate() {
        c.text((x + 10.0, y + NOTE_GAP + i as f32 * NOTE_LINE + (NOTE_LINE - 12.0 * 1.3) / 2.0), line, st);
    }
    c.names.push((r, BLUETOOTH_NOTE.to_string()));
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::sheets::sh;
    use super::super::tests::view;
    use super::*;
    use nova_system::{AudioInput, AudioOutput, OutputKind, Part, Sound};

    fn system(bluetooth: bool) -> SystemState {
        let mut inputs = vec![
            AudioInput { id: 71, name: "ALC1220 Analog".into(), kind: InputKind::Builtin, current: false },
            AudioInput { id: 57, name: "HyperX QuadCast".into(), kind: InputKind::Usb, current: true },
        ];
        if bluetooth {
            inputs.push(AudioInput { id: 76, name: "AirPods Pro".into(), kind: InputKind::Bluetooth, current: false });
        }
        let outputs = vec![AudioOutput { id: 79, name: "HyperX QuadCast".into(), kind: OutputKind::Usb, current: true }];
        SystemState { sound: Part::Ready(Sound { volume: 50, outputs, inputs, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn the_inputs_side_lists_the_microphones_and_says_what_bluetooth_costs() {
        let s = system(true);
        let v = view(&s);
        assert_eq!(sheet_items(ControlSheet::Mic, &v), [
            Action::OpenSheet(ControlSheet::Sound),
            Action::System(SystemChange::Input(71)),
            Action::System(SystemChange::Input(76)),
        ], "the side switch, then the inputs but the current one; no mute switch here");
        assert_eq!(rows(&v).iter().map(|r| (r.label.as_str(), r.right.as_str(), r.sel)).collect::<Vec<_>>(), [
            ("ALC1220 Analog", "Встроенный", false),
            ("HyperX QuadCast", "USB", true),
            ("AirPods Pro", "Bluetooth", false),
        ]);
        assert_eq!((room(&v), note_height(&v)), (4, NOTE_GAP + 2.0 * NOTE_LINE));
        let plain = system(false);
        assert_eq!((room(&view(&plain)), note_height(&view(&plain))), (5, 0.0), "no Bluetooth microphone: no note");
    }

    #[test]
    fn the_outputs_side_leads_to_the_inputs() {
        let s = system(true);
        let v = view(&s);
        let items = sheet_items(ControlSheet::Sound, &v);
        assert_eq!(items[..2], [Action::OpenSheet(ControlSheet::Mic), Action::System(SystemChange::Muted(true))], "the sides first, then the mute switch");
        let unknown = SystemState::default();
        assert_eq!(side_item(ControlSheet::Sound, &view(&unknown)), None, "sound not read yet: no sides");
        assert_eq!(side_item(ControlSheet::Wifi, &v), None);
        assert_eq!(ControlSheet::Mic.tile(), ControlSheet::Sound.tile(), "both sides grow from the sliders");
    }

    #[test]
    fn the_sheet_draws_the_sides_the_inputs_and_the_note() {
        let t = theme();
        let s = system(true);
        let scene = build(&ShellInput { control: Some(ControlView { sheet: Some(SheetView { kind: ControlSheet::Mic, ring: None }), ..view(&s) }), ..input(&t, &[]) }, &mut Mono);
        let texts = texts(&scene);
        for want in ["Звук", "Выход", "Вход", "ALC1220 Analog", "AirPods Pro", "Bluetooth"] {
            assert!(texts.contains(&want), "{want} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Микрофон Bluetooth")), "the note: {texts:?}");
        let side = scene.hits.iter().find(|h| h.action == Action::OpenSheet(ControlSheet::Sound)).expect("«Выход» opens the outputs").rect;
        let sheet = plate(&scene, "cc-sheet").unwrap();
        assert!((side.x + side.w / 2.0 - (sheet.x + sheet.w / 2.0)).abs() < sheet.w / 4.0, "the sides sit mid-head");
        assert!(side.y < sheet.y + sh::TOP + sh::HEAD, "in the head");
        assert!(scene.hits.iter().any(|h| h.action == Action::System(SystemChange::Input(76))), "AirPods' row chooses it");
        assert!(!scene.hits.iter().any(|h| matches!(h.action, Action::System(SystemChange::Muted(_)))), "no mute switch on the inputs");
    }
}
