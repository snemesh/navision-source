// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Диктовка (голосовой ввод): Vox on or off, its key and hands-free mode;
//! how long to hold and how long a pause ends a phrase, the way into the
//! dictionary ([`super::dictionary`]); the engine that hears and its key.

use super::*;

/// Диктовка in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Диктовка"
    }
    fn words(&self) -> &'static str {
        "голосовой ввод диктовка vox микрофон словарь dictation voice"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Диктовка", "Голосовой ввод: клавиша, распознавание и словарь")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Mic, a.sky)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Голосовой ввод Vox", "Клавиша диктовки", "Без рук", "Движок", "Порог удержания", "Пауза до финализации", "Словарь"]
    }
    fn deep(&self) -> &'static [Deep] {
        &DEEP
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        VoiceView { enabled: true, configured: true, trigger_label: "Правый ⌘", hands_free: true, hold_ms: 120, pause_s: 5, engines: &["Soniox", "OpenAI"], ..Default::default() }.into()
    }
}

/// The dictionary's page: the search opens it.
static DEEP: [Deep; 1] = [Deep { label: "Новое слово", go: SettingsAction::Voice(VoiceAction::Dict(DictAction::Open)) }];

/// What Диктовка shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct VoiceView<'a> {
    pub enabled: bool,
    /// A Soniox key is saved; it is being typed, with something in it; the
    /// keyring is at work.
    pub configured: bool,
    pub editing: bool,
    pub has_input: bool,
    pub busy: bool,
    pub status: &'a str,
    /// Caption of the dictation key, e.g. «Правый ⌘».
    pub trigger_label: &'a str,
    /// Waiting for a key press to assign as the dictation key.
    pub capturing: bool,
    pub hands_free: bool,
    pub hold_ms: u32,
    pub pause_s: u32,
    /// The engines that may hear dictation, by name; the chosen one (whose
    /// key the section shows) and its line.
    pub engines: &'a [&'a str],
    pub engine: usize,
    pub engine_note: &'a str,
    /// «Словарь», a row here and a page over the section when open.
    pub dict: DictView<'a>,
}

/// Hold thresholds offered, ms.
pub const VOICE_HOLD_STEPS: [u32; 6] = [120, 160, 200, 250, 300, 400];
/// Pauses before finalizing offered, s.
pub const VOICE_PAUSE_STEPS: [u32; 5] = [3, 4, 5, 7, 10];

/// Index of the step closest to `value`; a tie goes to the smaller step.
pub(crate) fn nearest_step(steps: &[u32], value: u32) -> usize {
    steps.iter().enumerate().min_by_key(|(_, s)| s.abs_diff(value)).map(|(i, _)| i).unwrap_or(0)
}

impl PageAction for VoiceAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            VoiceAction::EditKey => drawn(Role::TextField, "Ключ"),
            VoiceAction::PasteKey => drawn(Role::Button, "Вставить ключ"),
            VoiceAction::SaveKey => drawn(Role::Button, "Сохранить ключ"),
            VoiceAction::DeleteKey => drawn(Role::Button, "Удалить ключ"),
            VoiceAction::CaptureTrigger => drawn(Role::Button, "Клавиша диктовки"),
            VoiceAction::Hold(_) | VoiceAction::Pause(_) | VoiceAction::Engine(_) => drawn(Role::Radio, "Вариант"),
            VoiceAction::Dict(d) => d.access(false),
        }
    }
    /// Segments: a ghost of the plate where it would move.
    fn highlights(&self) -> bool {
        matches!(self, VoiceAction::Hold(_) | VoiceAction::Pause(_) | VoiceAction::Engine(_))
    }
}

impl<'a> From<VoiceView<'a>> for SettingsView<'a> {
    fn from(v: VoiceView<'a>) -> Self {
        SettingsView::new(section::VOICE, v)
    }
}

impl Body for VoiceView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
    fn subpage(&self) -> Option<Subpage<'_>> {
        self.dict.open.then(super::dictionary::subpage)
    }
}

fn section(c: &mut Ctx, v: &VoiceView, area: RectF, m: &mut dyn Measure) {
    if v.dict.open {
        return super::dictionary::section(c, &v.dict, area, m);
    }
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);
    let p = c.input.theme.palette(c.input.mode);
    let mut g = Group::new(c, "set-vox-group", mx, area.y, mw);
    let hint = format!("{}: удерживайте или нажмите дважды; Esc — отменить", v.trigger_label);
    let vox = Row::new("set-voice", "Голосовой ввод Vox", &hint, Trail::Switch(v.enabled, Action::Toggle(SettingKey::VoiceEnabled)));
    g.row(c, vox.icon(Icon::Pulse, c.input.theme.accent.sky), m);
    // The dictation key as a keycap; the row picks another one.
    let (label, sub) = if v.capturing { ("…", "Нажмите клавишу… Esc — отмена") } else { (v.trigger_label, "Нажмите, чтобы выбрать другую") };
    let cap = kbd_width(c, label, m);
    let placed = g.row(c, Row::new("set-vox-trigger", "Клавиша диктовки", sub, Trail::Space(cap, Size::S.height())), m);
    if v.capturing {
        // Waiting for a key: a ring as around the chosen theme.
        c.shadows("set-vox-trigger-ring", placed.control, Size::S.height() / 2.0, &[(0.0, 0.0, 3.0, p.ring_gap), (0.0, 0.0, 5.0, c.accent()[0])]);
    }
    kbd(c, "set-vox-trigger-key".into(), placed.control.x, placed.control.y, label, m);
    c.hits.push(Hit { rect: placed.rect, action: VoiceAction::CaptureTrigger.into() });
    g.row(c, Row::new("set-vox-free", "Без рук", "Двойное нажатие — запись до следующего", Trail::Switch(v.hands_free, Action::Toggle(SettingKey::VoiceHandsFree))), m);
    let y = g.end(c);

    // Units go to the subtitles: six labels with «мс» each grow too wide.
    let y = c.group_title(mx, y + row::GROUP_GAP, "Распознавание");
    let hold: Vec<String> = VOICE_HOLD_STEPS.iter().map(|ms| ms.to_string()).collect();
    let hold: Vec<&str> = hold.iter().map(|s| s.as_str()).collect();
    let pause: Vec<String> = VOICE_PAUSE_STEPS.iter().map(|s| s.to_string()).collect();
    let pause: Vec<&str> = pause.iter().map(|s| s.as_str()).collect();
    let set_hold = |i| VoiceAction::Hold(i).into();
    let set_pause = |i| VoiceAction::Pause(i).into();
    let mut g = Group::new(c, "set-vox-tune", mx, y, mw);
    let set_engine = |i| VoiceAction::Engine(i).into();
    let items = one_of(v.engines, v.engine);
    g.row(c, Row::new("set-vox-engine", "Движок", v.engine_note, Trail::Segments { items, tint: Tint::Clear, checks: false, action: &set_engine }), m);
    let items = one_of(&hold, nearest_step(&VOICE_HOLD_STEPS, v.hold_ms));
    g.row(c, Row::new("set-vox-hold", "Порог удержания", "Сколько держать клавишу до записи, мс", Trail::Segments { items, tint: Tint::Clear, checks: false, action: &set_hold }), m);
    let items = one_of(&pause, nearest_step(&VOICE_PAUSE_STEPS, v.pause_s));
    g.row(c, Row::new("set-vox-pause", "Пауза до финализации", "Тишина, после которой текст закрепляется, с", Trail::Segments { items, tint: Tint::Clear, checks: false, action: &set_pause }), m);
    super::dictionary::entry(c, &mut g, &v.dict, m);
    let y = g.end(c);

    let engine = v.engines.get(v.engine).copied().unwrap_or_default();
    let y = c.group_title(mx, y + row::GROUP_GAP, engine);
    let enter = format!("Введите ключ {engine}…");
    let title = if v.editing {
        if v.has_input { "Ключ: ••••••••••••" } else { &enter }
    } else if v.configured { "Ключ сохранён" } else { "Ключа ещё нет" };
    let buttons: [(&str, VoiceAction, Tint); 2] = if v.editing {
        [("Вставить ключ", VoiceAction::PasteKey, Tint::Clear), ("Сохранить", VoiceAction::SaveKey, Tint::Accent(c.accent()[1]))]
    } else if v.configured {
        [("Изменить", VoiceAction::EditKey, Tint::Clear), ("Удалить", VoiceAction::DeleteKey, Tint::Clear)]
    } else {
        [("Добавить ключ", VoiceAction::EditKey, Tint::Accent(c.accent()[1])), ("Удалить", VoiceAction::DeleteKey, Tint::Clear)]
    };
    let shown = if v.configured || v.editing { &buttons[..] } else { &buttons[..1] };
    let widths: Vec<f32> = shown.iter().map(|(label, ..)| c.button_width(Size::M, label, m)).collect();
    let room = widths.iter().sum::<f32>() + nova_paint::button::ROW_GAP * (shown.len() as f32 - 1.0);
    let mut g = Group::new(c, "vox-key-field", mx, y, mw);
    let placed = g.row(c, Row::new("vox-key", title, "Хранится в системной связке ключей", Trail::Space(room, Size::M.height())), m);
    if !v.busy {
        c.hits.push(Hit { rect: placed.rect, action: VoiceAction::EditKey.into() });
    }
    let mut bx = placed.control.x;
    for (i, ((label, action, tint), bw)) in shown.iter().zip(widths).enumerate() {
        let action = &Action::from(*action);
        let b = nova_paint::Button::new(label, Size::M).tint(*tint).hovered(c.hovered(RectF::new(bx, placed.control.y, bw, Size::M.height()), action));
        let rect = c.button(format!("vox-key-btn-{i}"), bx, placed.control.y, b, m);
        if !v.busy {
            c.hits.push(Hit { rect, action: action.clone() });
        }
        bx += bw + nova_paint::button::ROW_GAP;
    }
    let y = g.end(c);
    let status = if v.busy { "Работа со связкой ключей…" } else { v.status };
    let goes = format!("Микрофон — системный по умолчанию; при записи звук уходит в {engine}.");
    let lines = [goes.as_str(), "Текст печатается в поле, а где приложение не умеет — через буфер обмена.", status];
    c.footnotes(mx, y, mw, bottom, &lines, m);
}

impl Body for VoiceModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let engines: Vec<&str> = self.engines.iter().map(String::as_str).collect();
        let d = &self.dict;
        let dict = DictView { open: d.open, rows: &d.rows, word: FieldView::of(&d.word), heard: FieldView::of(&d.heard), note: &d.note };
        let v = VoiceView {
            enabled: self.enabled,
            configured: self.configured,
            editing: self.editing,
            has_input: self.has_input,
            busy: self.busy,
            status: &self.status,
            trigger_label: &self.trigger_label,
            capturing: self.capturing,
            hands_free: self.hands_free,
            hold_ms: self.hold_ms,
            pause_s: self.pause_s,
            engines: &engines,
            engine: self.engine,
            engine_note: &self.engine_note,
            dict,
        };
        v.draw(c, area, m)
    }
    fn subpage(&self) -> Option<Subpage<'_>> {
        self.dict.open.then(super::dictionary::subpage)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    /// The section's sample with `dict`.
    pub(in super::super) fn sample(dict: DictView<'static>) -> VoiceView<'static> {
        VoiceView { enabled: true, configured: true, trigger_label: "Правый ⌘", hands_free: true, hold_ms: 120, pause_s: 5, engines: &["Soniox", "OpenAI"], dict, ..Default::default() }
    }

    #[test]
    fn the_dictation_key_is_a_keycap_ringed_while_it_waits() {
        let t = theme();
        let ring = |capturing| scene(&t, VoiceView { capturing, ..sample(DictView::default()) }.into()).prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id.starts_with("set-vox-trigger-ring")));
        assert!(ring(true) && !ring(false));
        let s = scene(&t, view(section::VOICE));
        assert!(texts(&s).contains(&"Правый ⌘"));
        assert!(s.hits.iter().any(|h| h.action == VoiceAction::CaptureTrigger.into()));
    }

    #[test]
    fn the_key_s_buttons_follow_what_is_being_done() {
        let t = theme();
        let actions = |v: SettingsView<'static>| scene(&t, v).hits.into_iter().map(|h| h.action).collect::<Vec<_>>();
        let (delete, save, paste) = (Action::from(VoiceAction::DeleteKey), Action::from(VoiceAction::SaveKey), Action::from(VoiceAction::PasteKey));
        let saved = actions(view(section::VOICE));
        assert!(saved.contains(&delete) && !saved.contains(&save));
        let a = actions(VoiceView { editing: true, ..sample(DictView::default()) }.into());
        assert!(a.contains(&paste) && a.contains(&save));
        assert!(!actions(VoiceView { configured: false, ..sample(DictView::default()) }.into()).contains(&delete), "nothing to delete");
    }

    #[test]
    fn the_engine_is_chosen_by_segments_and_its_key_follows() {
        let t = theme();
        let s = scene(&t, VoiceView { engine: 1, ..sample(DictView::default()) }.into());
        for i in 0..2 {
            assert!(s.hits.iter().any(|h| h.action == VoiceAction::Engine(i).into()), "{i}");
        }
        assert!(texts(&s).contains(&"OpenAI"), "the key's group is the chosen engine's");
        assert!(!texts(&s).iter().any(|t| t.contains("Soniox.")), "the sound goes to the chosen engine");
    }

    #[test]
    fn the_section_fits_the_window() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1080.0), view(section::VOICE));
        let key = plate(&s, "vox-key-field").unwrap();
        assert!(key.y + key.h <= floor(&s), "{key:?}");
    }
}
