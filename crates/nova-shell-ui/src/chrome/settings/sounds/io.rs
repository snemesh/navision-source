// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук → «Выход и вход»: the system's volume, where sound goes,
//! what records (the default microphone, which the Помощник's voice
//! follows), and «Громкость программ ›» — a page under this one with each
//! program's own volume, what the voice lowers, and «Вернуть 100 %». The
//! control centre's sound sheet shows the same: these controls send the
//! same changes ([`SystemChange`], [`SliderKey::Volume`], [`SliderKey::Stream`]).

use super::super::picker::{self, pk};
use super::super::*;
use super::{slide, SLIDER_W};
use crate::chrome::control::streams::note;
use nova_paint::slider;
use nova_settings::{IoMenu, SoundsAction, SoundsModel};
use nova_system::audio_input::BLUETOOTH_NOTE;
use nova_system::{InputKind, Part, Sound};

/// The speaker that mutes, beside a slider.
const MUTE: f32 = 26.0;
const MUTE_GAP: f32 = 8.0;
/// «3 программы» before the row's «›».
const VALUE_GAP: f32 = 6.0;
const CHEVRON: f32 = 14.0;
/// What «Вход» says under it, unless a Bluetooth microphone records.
const INPUT_SUB: &str = "Микрофон по умолчанию; голос Помощника следует за ним";

/// Where the pop-up buttons of «Выход и вход» went, for their menus.
#[derive(Default)]
pub(super) struct Menus {
    output: RectF,
    input: RectF,
}

/// «Выход и вход» from `y`; returns its bottom.
pub(super) fn group(v: &SoundsModel, c: &mut Ctx, x: f32, y: f32, w: f32, menus: &mut Menus, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "Выход и вход");
    let mut g = Group::new(c, "set-sounds-io", x, y, w);
    let s = match &v.system {
        Part::Ready(s) => s,
        Part::Unknown => {
            g.row(c, Row::new("set-sounds-io-wait", "Звук системы", "Узнаю у PipeWire, куда идёт звук…", Trail::None), m);
            return g.end(c);
        }
        Part::Missing => {
            let sub = "PipeWire не отвечает: громкость и устройства пока не изменить";
            g.row(c, Row::new("set-sounds-io-none", "Звук системы недоступен", sub, Trail::None), m);
            return g.end(c);
        }
    };
    volume(c, &mut g, s, m);
    let outputs: Vec<String> = s.outputs.iter().map(|o| o.name.clone()).collect();
    let now = s.outputs.iter().find(|o| o.current).map_or(s.output.clone(), |o| o.name.clone());
    menus.output = choose(c, &mut g, ("set-sounds-output", "Выход", "Куда идёт звук"), (&outputs, &now), v.io_menu == Some(IoMenu::Output), IoMenu::Output, m);
    let inputs: Vec<String> = s.inputs.iter().map(|i| i.name.clone()).collect();
    let current = s.inputs.iter().find(|i| i.current);
    let sub = if current.is_some_and(|i| i.kind == InputKind::Bluetooth) { BLUETOOTH_NOTE } else { INPUT_SUB };
    let now = current.map(|i| i.name.clone()).unwrap_or_default();
    menus.input = choose(c, &mut g, ("set-sounds-input", "Вход", sub), (&inputs, &now), v.io_menu == Some(IoMenu::Input), IoMenu::Input, m);
    programs_row(c, &mut g, s, m);
    g.end(c)
}

/// «Громкость»: the default output's volume, and a speaker that mutes it.
fn volume(c: &mut Ctx, g: &mut Group, s: &Sound, m: &mut dyn Measure) {
    let sw = SLIDER_W.min(g.width() * 0.45);
    let placed = g.row(c, Row::new("set-sounds-main", "Громкость", "Общая громкость системы", Trail::Space(MUTE + MUTE_GAP + sw, MUTE)), m);
    let at = placed.control;
    mute(c, "set-sounds-main-mute", RectF::new(at.x, at.y, MUTE, MUTE), s.muted, Action::System(SystemChange::Muted(!s.muted)), "общий звук");
    let track = RectF::new(at.x + MUTE + MUTE_GAP, at.y + (MUTE - slider::HEIGHT) / 2.0, sw, slider::HEIGHT);
    slide(c, "set-sounds-main-slider", track, (f32::from(s.volume.min(100)) / 100.0, s.muted), SliderKey::Volume, m);
}

/// A row with a pop-up button over `list`, `now` on it; where the button went.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame, the group, the row's words, the list and the menu, and the measure; each is used once
fn choose(
    c: &mut Ctx,
    g: &mut Group,
    (id, title, sub): (&str, &str, &str),
    (list, now): (&[String], &str),
    open: bool,
    which: IoMenu,
    m: &mut dyn Measure,
) -> RectF {
    if list.is_empty() {
        let none = if which == IoMenu::Output { "Нет выходов звука" } else { "Нет микрофонов" };
        g.row(c, Row::new(id, title, none, Trail::None), m);
        return RectF::default();
    }
    let pw = picker::width(c, list, m);
    let at = g.row(c, Row::new(id, title, sub, Trail::Space(pw, pk::H)), m).control;
    let r = RectF::new(at.x, at.y, pw, pk::H);
    picker::button(c, &format!("{id}-pick"), r, now, open, SoundsAction::IoMenu(which).into(), m);
    r
}

/// «Громкость программ ›» with how many programs play.
fn programs_row(c: &mut Ctx, g: &mut Group, s: &Sound, m: &mut dyn Measure) {
    let n = s.streams.len();
    let value = if n == 0 { "нет".to_string() } else { format!("{n} {}", nova_words::plural(n, ["программа", "программы", "программ"])) };
    let st = c.ts(13.0, 400, c.text2());
    let vw = m.text_width(&value, &st).ceil();
    let sub = "Музыка, браузер и то, что приглушено голосом";
    let placed = g.row(c, Row::new("set-sounds-programs", "Громкость программ", sub, Trail::Space(vw + VALUE_GAP + CHEVRON, CHEVRON)), m);
    let action = Action::from(SoundsAction::Programs(true));
    let rect = placed.rect;
    if c.hovered(rect, &action) {
        let shade = c.pal().line;
        let lit = RectF::new(rect.x + 3.0, rect.y + 3.0, rect.w - 6.0, rect.h - 6.0);
        c.plate("set-sounds-programs-hover", lit, PlateStyle::fill(row::GROUP_R - 3.0, shade, shade));
    }
    let at = placed.control;
    c.text((at.x, at.y + (CHEVRON - 13.0 * 1.3) / 2.0), value, st);
    c.icon(RectF::new(at.x + vw + VALUE_GAP, at.y, CHEVRON, CHEVRON), Icon::ChevronRight, c.text2());
    c.hits.push(Hit { rect, action });
}

/// A speaker that mutes or unmutes, named for screen readers with `what`.
fn mute(c: &mut Ctx, id: &str, r: RectF, muted: bool, action: Action, what: &str) {
    if c.hovered(r, &action) {
        c.hover_plate(format!("{id}-hover"), r);
    }
    let glyph = if muted { Icon::VolumeOff } else { Icon::Volume };
    c.icon(RectF::new(r.x + 5.5, r.y + 5.5, 15.0, 15.0), glyph, c.text2());
    c.hits.push(Hit { rect: r, action });
    c.names.push((r, format!("{}: {what}", if muted { "Включить звук" } else { "Выключить звук" })));
}

/// The open menu of «Выход и вход», over the page.
pub(super) fn menu(v: &SoundsModel, c: &mut Ctx, at: &Menus, m: &mut dyn Measure) {
    let (Some(which), Some(s)) = (v.io_menu, v.system.ready()) else { return };
    let close = SoundsAction::CloseMenu.into();
    match which {
        IoMenu::Output => {
            let (names, ids): (Vec<String>, Vec<u32>) = s.outputs.iter().map(|o| (o.name.clone(), o.id)).unzip();
            let now = s.outputs.iter().position(|o| o.current).unwrap_or(usize::MAX);
            let pick = move |i: usize| SoundsAction::Output(ids.get(i).copied().unwrap_or_default()).into();
            picker::list(c, "set-sounds-output-menu", at.output, (&names, now), &pick, close, m);
        }
        IoMenu::Input => {
            let (names, ids): (Vec<String>, Vec<u32>) = s.inputs.iter().map(|i| (i.name.clone(), i.id)).unzip();
            let now = s.inputs.iter().position(|i| i.current).unwrap_or(usize::MAX);
            let pick = move |i: usize| SoundsAction::Input(ids.get(i).copied().unwrap_or_default()).into();
            picker::list(c, "set-sounds-input-menu", at.input, (&names, now), &pick, close, m);
        }
    }
}

/// «Громкость программ»: back to the page, each program's stream with its
/// volume and a speaker, then «Вернуть 100 %».
pub(super) fn programs(v: &SoundsModel, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let back = Action::from(SoundsAction::Programs(false));
    let label = "‹ Звук";
    let bw = c.button_width(Size::S, label, m);
    let b = nova_paint::Button::new(label, Size::S).tint(Tint::Clear).hovered(c.hovered(RectF::new(x, area.y, bw, Size::S.height()), &back));
    let rect = c.button("set-sounds-programs-back", x, area.y, b, m);
    c.hits.push(Hit { rect, action: back });
    let y = c.group_title(x, area.y + Size::S.height() + row::GROUP_GAP, "Громкость программ");
    let mut g = Group::new(c, "set-sounds-streams", x, y, w);
    let streams = match &v.system {
        Part::Ready(s) => &s.streams,
        Part::Unknown => {
            g.row(c, Row::new("set-sounds-streams-wait", "Узнаю, какие программы играют…", "", Trail::None), m);
            g.end(c);
            return;
        }
        Part::Missing => {
            g.row(c, Row::new("set-sounds-streams-none", "Звук системы недоступен", "PipeWire не отвечает", Trail::None), m);
            g.end(c);
            return;
        }
    };
    if streams.is_empty() {
        let sub = "Когда программа заиграет, её громкость появится здесь";
        g.row(c, Row::new("set-sounds-streams-empty", "Сейчас ни одна программа не играет звук", sub, Trail::None), m);
        g.end(c);
        return;
    }
    let sw = SLIDER_W.min(w * 0.4);
    for s in streams {
        let id = format!("set-sounds-stream-{}", s.id);
        let placed = g.row(c, Row::new(&id, &s.name, note(s).unwrap_or(""), Trail::Space(MUTE + MUTE_GAP + sw, MUTE)), m);
        let at = placed.control;
        let toggle = Action::System(SystemChange::StreamMuted { id: s.id, muted: !s.muted });
        mute(c, &format!("{id}-mute"), RectF::new(at.x, at.y, MUTE, MUTE), s.muted, toggle, &s.name);
        let track = RectF::new(at.x + MUTE + MUTE_GAP, at.y + (MUTE - slider::HEIGHT) / 2.0, sw, slider::HEIGHT);
        slide(c, &format!("{id}-slider"), track, (f32::from(s.volume.min(100)) / 100.0, s.muted), SliderKey::Stream(s.id), m);
        c.names.push((track, format!("Громкость: {}", s.name)));
    }
    let y = g.end(c);
    let mut g = Group::new(c, "set-sounds-full", x, y + row::GROUP_GAP, w);
    let label = "Вернуть 100 %";
    let bw = c.button_width(Size::S, label, m);
    let sub = "Громкость каждой программы — полная, звук включён";
    let placed = g.row(c, Row::new("set-sounds-full-row", "Вернуть всем 100 %", sub, Trail::Space(bw, Size::S.height())), m);
    let at = placed.control;
    c.row_buttons("set-sounds-full-b", "Вернуть всем 100 %", at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, SoundsAction::StreamsFull.into())], m);
    g.end(c);
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::{app, has, sample};
    use super::*;

    #[test]
    fn output_and_input_open_their_menus_and_choose_by_the_device_s_own_id() {
        let mut v = sample();
        v.io_menu = Some(IoMenu::Output);
        let s = app(&v.clone().into(), (1331.0, 922.0), 0.0);
        let list = plate(&s, "set-sounds-output-menu").expect("the outputs' menu");
        let button = plate(&s, "set-sounds-output-pick").unwrap();
        assert!(list.y >= button.y + button.h || list.y + list.h <= button.y, "beside its button");
        assert!(has(&s, SoundsAction::Output(40)) && has(&s, SoundsAction::Output(41)));
        assert!(texts(&s).contains(&"U28E590 HDMI"));
        v.io_menu = Some(IoMenu::Input);
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        assert!(has(&s, SoundsAction::Input(51)) && !has(&s, SoundsAction::Output(41)), "one menu at a time");
    }

    #[test]
    fn a_bluetooth_microphone_says_what_it_costs() {
        let mut v = sample();
        if let Part::Ready(s) = &mut v.system {
            s.inputs[0].kind = InputKind::Bluetooth;
        }
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        assert!(texts(&s).iter().any(|t| t.starts_with("Микрофон Bluetooth")), "{:?}", texts(&s));
    }

    #[test]
    fn the_volume_mutes_and_slides_as_the_control_centre_s() {
        let s = app(&sample().into(), (1331.0, 922.0), 0.0);
        assert!(has(&s, Action::System(SystemChange::Muted(true))));
        assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Volume, _))));
    }

    #[test]
    fn programs_page_has_each_stream_its_volume_and_the_way_back() {
        let mut v = sample();
        v.programs = true;
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        for id in [60, 61, 62] {
            assert!(s.hits.iter().any(|h| matches!(h.action, Action::Slide(SliderKey::Stream(i), _) if i == id)), "stream {id}");
            assert!(has(&s, Action::System(SystemChange::StreamMuted { id, muted: true })), "mute {id}");
        }
        assert!(texts(&s).contains(&"Приглушено голосом"));
        assert!(has(&s, SoundsAction::StreamsFull) && has(&s, SoundsAction::Programs(false)));
        assert!(!has(&s, SoundsAction::Play(0)), "the page under it is not drawn");
    }

    #[test]
    fn nothing_known_yet_or_no_pipewire_says_so() {
        for (system, words) in [(Part::Unknown, "Звук системы"), (Part::Missing, "Звук системы недоступен")] {
            let v = SoundsModel { system, ..sample() };
            let s = app(&v.into(), (1331.0, 922.0), 0.0);
            assert!(texts(&s).contains(&words), "{words}");
            assert!(!has(&s, SoundsAction::Programs(true)));
        }
        let mut v = sample();
        if let Part::Ready(s) = &mut v.system {
            s.streams.clear();
        }
        v.programs = true;
        let s = app(&v.into(), (1331.0, 922.0), 0.0);
        assert!(texts(&s).contains(&"Сейчас ни одна программа не играет звук"));
    }
}
