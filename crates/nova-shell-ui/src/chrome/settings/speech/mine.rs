// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Мои голоса»: voices the provider made from a recording of a person —
//! each with its state (обрабатывается → готов, or why it failed), ▶ to
//! hear it, «Удалить», and a press to read with it — and the steps of
//! making a new one: a sample recorded from the microphone (a text to read
//! aloud, the level, the time up to the limit, «Стоп») or picked as a file;
//! the take heard back; a name; the consent; then sending it off and
//! following it until it is ready.

use super::*;

/// A cloned voice in the list.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CloneRow<'a> {
    pub name: &'a str,
    /// Its state in words.
    pub line: &'a str,
    pub tone: Tone,
    pub chosen: bool,
    pub playing: bool,
    /// It reads: it can be heard and chosen.
    pub ready: bool,
}

/// Where the making of a new voice is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CloneStep<'a> {
    /// Record or pick a file.
    Source { max_s: u32 },
    /// Reading `script` aloud: seconds so far of `max`, the last levels.
    Recording { script: &'a str, elapsed: f32, max: f32, levels: &'a [f32] },
    /// A take to hear, name and agree to.
    Take { what: &'a str, playing: bool, name: FieldView<'a>, consent: bool, ready: bool, warn: &'a str },
    /// Sent off and followed; `done` when it ended (ready or failed).
    Working { title: &'a str, line: &'a str, tone: Tone, done: bool },
}

/// The steps of a new voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WizardView<'a> {
    pub step: CloneStep<'a>,
    /// What went wrong, in plain words.
    pub error: &'a str,
}

/// The tab.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MinePanel<'a> {
    pub list: &'a [CloneRow<'a>],
    pub busy: bool,
    pub error: &'a str,
    pub wizard: Option<WizardView<'a>>,
}

const ROW_H: f32 = 52.0;

pub(super) fn panel(c: &mut Ctx, p: &MinePanel, area: RectF, m: &mut dyn Measure) {
    match &p.wizard {
        Some(w) => wizard(c, w, area, m),
        None => list(c, p, area, m),
    }
}

/// «Новый голос» at the right of a title line.
fn title_line(c: &mut Ctx, area: RectF, title: &str, right: &[(&str, Option<Icon>, Tint, SpeechAction)], m: &mut dyn Measure) -> f32 {
    let h = Size::M.height();
    let st = c.ts(13.0, 600, c.text_color());
    c.text((area.x + 2.0, area.y + (h - 13.0 * 1.3) / 2.0), title, st);
    let widths: Vec<f32> = right.iter().map(|(l, i, ..)| button_width(l, *i, m)).collect();
    let mut x = area.x + area.w - widths.iter().sum::<f32>() - 8.0 * (right.len() as f32 - 1.0).max(0.0);
    for (i, ((label, icon, tint, action), w)) in right.iter().zip(widths).enumerate() {
        button(c, &format!("set-speech-mine-head-{i}"), x, area.y, label, *icon, *tint, Action::from(*action), false, m);
        x += w + 8.0;
    }
    area.y + h + 10.0
}

fn list(c: &mut Ctx, p: &MinePanel, area: RectF, m: &mut dyn Measure) {
    let accent = Tint::Accent(c.accent()[1]);
    let y = title_line(c, area, "Голоса из ваших записей", &[("Новый голос", Some(Icon::Plus), accent, SpeechAction::CloneNew)], m);
    if p.list.is_empty() {
        let h = (area.y + area.h - y).min(150.0);
        let r = RectF::new(area.x, y, area.w, h);
        let fill = c.group_fill();
        c.plate("set-speech-mine-empty", r, PlateStyle { ring: c.pal().hair_soft, ..PlateStyle::fill(14.0, fill, fill) });
        let ic = RectF::new(r.x + (r.w - 40.0) / 2.0, r.y + 22.0, 40.0, 40.0);
        c.squircle("set-speech-mine-empty-ic", ic, Icon::Mic, c.input.theme.accent.rose);
        let lines = if p.busy { ["Загружаю ваши голоса…", ""] } else { ["Здесь будут голоса, сделанные из ваших записей", "Запишите 10–20 секунд спокойной речи или выберите файл"] };
        for (k, line) in lines.iter().enumerate() {
            let st = if k == 0 { c.ts(13.5, 500, c.text_color()) } else { c.ts(12.5, 400, c.text2()) };
            let line = m.ellipsize(line, r.w - 40.0, &st);
            let lw = m.text_width(&line, &st);
            c.text((r.x + (r.w - lw) / 2.0, ic.y + 52.0 + k as f32 * 20.0), line, st);
        }
        note(c, area.x + 2.0, r.y + r.h + 6.0, area.w, p.error, Tone::Bad, m);
        return;
    }
    let fits = (((area.y + area.h - y - 24.0) / ROW_H).floor().max(1.0)) as usize;
    let mut g = Group::new(c, "set-speech-mine", area.x, y, area.w);
    for (i, row) in p.list.iter().enumerate().take(fits) {
        let r = g.custom(c, ROW_H, 44.0);
        clone_row(c, i, row, r, m);
    }
    let bottom = g.end(c);
    let more = p.list.len().saturating_sub(fits);
    let more = if more > 0 { format!("И ещё {more}") } else { String::new() };
    let error = if p.error.is_empty() { more.as_str() } else { p.error };
    note(c, area.x + 2.0, bottom + 6.0, area.w, error, if p.error.is_empty() { Tone::Muted } else { Tone::Bad }, m);
}

fn clone_row(c: &mut Ctx, i: usize, row: &CloneRow, r: RectF, m: &mut dyn Measure) {
    let id = format!("set-speech-mine-{i}");
    let use_it = Action::from(SpeechAction::CloneUse(i));
    if row.ready {
        if c.hovered(r, &use_it) {
            let fill = c.pal().line;
            c.plate(format!("{id}-hover"), r, PlateStyle::fill(0.0, fill, fill));
        }
        c.hits.push(Hit { rect: r, action: use_it });
    }
    // The voice's initial on a disc of the accent.
    let disc = RectF::new(r.x + row::PAD, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0);
    let style = c.gradient(16.0, c.input.theme.accent.rose);
    c.raised(format!("{id}-disc"), disc, style, &[(1.0, 2.0, 0.0, c.pal().shadow_soft)]);
    let initial: String = row.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
    let is = c.ts(14.0, 700, c.on_accent());
    let iw = m.text_width(&initial, &is);
    c.text((disc.x + (disc.w - iw) / 2.0, disc.y + (disc.h - 14.0 * 1.3) / 2.0), initial, is);

    let del_w = button_width("Удалить", Some(Icon::Trash), m);
    let right = r.x + r.w - row::PAD;
    let del_x = right - del_w;
    let play = RectF::new(del_x - 10.0 - 30.0, r.y + (r.h - 30.0) / 2.0, 30.0, 30.0);
    let tx = disc.x + 32.0 + 12.0;
    let tw = play.x - 12.0 - tx - if row.chosen { 22.0 } else { 0.0 };
    let ns = c.ts(14.0, 500, c.text_color());
    c.text((tx, r.y + 8.0), m.ellipsize(row.name, tw, &ns), ns);
    status(c, &id, tx, r.y + 36.0, tw, row.line, row.tone, m);
    if row.chosen {
        let tick = c.accent()[1];
        c.icon(RectF::new(play.x - 12.0 - 16.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), Icon::Check, tick);
    }
    if row.ready {
        round(c, &format!("{id}-play"), play, if row.playing { Icon::Stop } else { Icon::Play }, row.playing, Action::from(SpeechAction::ClonePlay(i)));
    }
    button(c, &format!("{id}-delete"), del_x, r.y + (r.h - Size::M.height()) / 2.0, "Удалить", Some(Icon::Trash), Tint::Clear, Action::from(SpeechAction::CloneDelete(i)), false, m);
}

/// The steps of a new voice, in a group of their own.
fn wizard(c: &mut Ctx, w: &WizardView, area: RectF, m: &mut dyn Measure) {
    let cancel = ("Отмена", None, Tint::Clear, SpeechAction::CloneCancel);
    let done = matches!(w.step, CloneStep::Working { done: true, .. });
    let head: &[(&str, Option<Icon>, Tint, SpeechAction)] = if done { &[] } else { std::slice::from_ref(&cancel) };
    let y = title_line(c, area, "Новый голос", head, m);
    let body = RectF::new(area.x, y, area.w, area.y + area.h - y);
    match w.step {
        CloneStep::Source { max_s } => source(c, body, max_s, m),
        CloneStep::Recording { script, elapsed, max, levels } => recording(c, body, script, elapsed, max, levels, m),
        CloneStep::Take { what, playing, name, consent, ready, warn } => take(c, body, what, playing, &name, consent, ready, warn, m),
        CloneStep::Working { title, line, tone, done } => working(c, body, title, line, tone, done, m),
    }
    note(c, area.x + 2.0, area.y + area.h - 17.0, area.w, w.error, Tone::Bad, m);
}

/// Two big choices: record, or pick a file.
fn source(c: &mut Ctx, r: RectF, max_s: u32, m: &mut dyn Measure) {
    let gap = 12.0;
    let w = ((r.w - gap) / 2.0).floor();
    let h = 128.0f32.min(r.h - 24.0);
    let record_sub = format!("Прочитайте текст вслух, до {max_s} секунд");
    let choices = [
        (SpeechAction::CloneRecord, Icon::Mic, c.input.theme.accent.rose, "Записать образец", record_sub.as_str()),
        (SpeechAction::CloneFile, Icon::Folder, c.input.theme.accent.sky, "Выбрать файл", "WAV, MP3, FLAC или OGG, один голос"),
    ];
    for (i, (action, icon, colors, title, sub)) in choices.into_iter().enumerate() {
        let b = RectF::new(r.x + i as f32 * (w + gap), r.y, w, h);
        let action = Action::from(action);
        let fill = if c.hovered(b, &action) { c.pal().line } else { c.group_fill() };
        let base = c.group_fill();
        c.plate(format!("set-speech-source-{i}"), b, PlateStyle { ring: c.pal().hair_soft, ..PlateStyle::fill(14.0, base, base) });
        if fill != base {
            c.plate(format!("set-speech-source-{i}-tint"), b, PlateStyle::fill(14.0, fill, fill));
        }
        let ic = RectF::new(b.x + (b.w - 44.0) / 2.0, b.y + 18.0, 44.0, 44.0);
        c.squircle(&format!("set-speech-source-{i}-ic"), ic, icon, colors);
        for (k, (text, st)) in [(title, c.ts(15.0, 600, c.text_color())), (sub, c.ts(12.5, 400, c.text2()))].into_iter().enumerate() {
            let line = m.ellipsize(text, b.w - 24.0, &st);
            let lw = m.text_width(&line, &st);
            c.text((b.x + (b.w - lw) / 2.0, ic.y + 54.0 + k as f32 * 21.0), line, st);
        }
        c.hits.push(Hit { rect: b, action });
    }
}

/// The text to read, the level, the time, «Стоп».
fn recording(c: &mut Ctx, r: RectF, script: &str, elapsed: f32, max: f32, levels: &[f32], m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-speech-recording", r.x, r.y, r.w);
    let st = c.ts(15.0, 400, c.text_color());
    let lines = nova_paint::wrap::lines(script, r.w - 2.0 * 20.0, usize::MAX, &st, m).lines;
    let fit = (((r.h - 92.0 - 28.0) / 22.0).floor().max(1.0)) as usize;
    let shown = lines.len().min(fit);
    let box_ = g.custom(c, 28.0 + shown as f32 * 22.0, 0.0);
    let ls = c.ts(11.5, 600, c.text2());
    c.text((box_.x + 20.0, box_.y + 10.0), "ПРОЧИТАЙТЕ ВСЛУХ", TextStyle { tracking: 0.06, ..ls });
    for (k, line) in lines.iter().take(shown).enumerate() {
        c.text((box_.x + 20.0, box_.y + 28.0 + k as f32 * 22.0 + (22.0 - 15.0 * 1.3) / 2.0), line.clone(), st);
    }
    let meter = g.custom(c, 64.0, 0.0);
    // A red dot, the time, the level as bars, «Стоп».
    let dot = c.input.theme.accent.danger;
    let cy = meter.y + meter.h / 2.0;
    c.plate("set-speech-rec-dot", RectF::new(meter.x + 20.0, cy - 5.0, 10.0, 10.0), PlateStyle::fill(5.0, dot, dot));
    let secs = |s: f32| format!("{}:{:02}", (s as u32) / 60, (s as u32) % 60);
    let time = format!("{} / {}", secs(elapsed), secs(max));
    let ts = TextStyle { mono: true, ..c.ts(14.0, 600, c.text_color()) };
    let tw = m.text_width(&time, &ts);
    c.text((meter.x + 38.0, cy - 14.0 * 1.3 / 2.0), time, ts);
    let stop_w = button_width("Стоп", Some(Icon::Stop), m);
    let stop_x = meter.x + meter.w - row::PAD - stop_w;
    button(c, "set-speech-rec-stop", stop_x, cy - Size::M.height() / 2.0, "Стоп", Some(Icon::Stop), Tint::Accent(c.accent()[1]), Action::from(SpeechAction::CloneStop), false, m);
    let bars_x = meter.x + 38.0 + tw + 20.0;
    let bars_w = stop_x - 20.0 - bars_x;
    let n = ((bars_w / 6.0).floor() as usize).min(64);
    let accent = c.accent();
    for k in 0..n {
        // The newest at the right.
        let level = levels.len().checked_sub(n - k).and_then(|j| levels.get(j)).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let h = 3.0 + level * 30.0;
        let color = if level > 0.02 { accent[1] } else { c.pal().track };
        c.plate(format!("set-speech-rec-bar-{k}"), RectF::new(bars_x + k as f32 * 6.0, cy - h / 2.0, 3.5, h), PlateStyle::fill(1.75, color, color));
    }
    // How much of the limit is used, under the bars.
    let used = (elapsed / max.max(1.0)).clamp(0.0, 1.0);
    let track = c.pal().track;
    c.plate("set-speech-rec-track", RectF::new(meter.x + 20.0, meter.y + meter.h - 6.0, meter.w - 40.0, 2.0), PlateStyle::fill(1.0, track, track));
    c.plate("set-speech-rec-used", RectF::new(meter.x + 20.0, meter.y + meter.h - 6.0, (meter.w - 40.0) * used, 2.0), PlateStyle::fill(1.0, accent[1], accent[1]));
    g.end(c);
}

/// The take: hear it, record again or pick another file; its name; consent; send.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn take(c: &mut Ctx, r: RectF, what: &str, playing: bool, name: &FieldView, consent: bool, ready: bool, warn: &str, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-speech-take", r.x, r.y, r.w);
    let line = g.custom(c, 56.0, 0.0);
    let play = RectF::new(line.x + row::PAD, line.y + 13.0, 30.0, 30.0);
    round(c, "set-speech-take-play", play, if playing { Icon::Stop } else { Icon::Play }, playing, Action::from(SpeechAction::CloneHear));
    let again_w = button_width("Записать заново", Some(Icon::Mic), m);
    let file_w = button_width("Другой файл", Some(Icon::Folder), m);
    let file_x = line.x + line.w - row::PAD - file_w;
    let again_x = file_x - 8.0 - again_w;
    let by = line.y + (line.h - Size::M.height()) / 2.0;
    button(c, "set-speech-take-again", again_x, by, "Записать заново", Some(Icon::Mic), Tint::Clear, Action::from(SpeechAction::CloneRecord), false, m);
    button(c, "set-speech-take-file", file_x, by, "Другой файл", Some(Icon::Folder), Tint::Clear, Action::from(SpeechAction::CloneFile), false, m);
    let tx = play.x + 30.0 + 12.0;
    let ws = c.ts(14.0, 500, c.text_color());
    c.text((tx, line.y + (line.h - 14.0 * 1.3) / 2.0), m.ellipsize(what, again_x - 12.0 - tx, &ws), ws);

    let named = g.custom(c, 56.0, 0.0);
    let ns = c.ts(row::TITLE.0, 500, c.text_color());
    let label = "Имя голоса";
    let lw = m.text_width(label, &ns);
    c.text((named.x + row::PAD, named.y + (named.h - row::TITLE.0 * 1.3) / 2.0), label, ns);
    let fx = named.x + row::PAD + lw + 20.0;
    let at = |b| Action::from(SpeechAction::Caret(FieldId::CloneName, b));
    let shown = FieldView { placeholder: "Например, «Мой голос»", ..*name };
    c.field("set-speech-clone-name", RectF::new(fx, named.y + (named.h - field::H) / 2.0, named.x + named.w - row::PAD - fx, field::H), &shown, 1, &at, m);

    let agree = g.custom(c, 48.0, 0.0);
    let action = Action::from(SpeechAction::CloneConsent);
    let boxr = RectF::new(agree.x + row::PAD, agree.y + (agree.h - 20.0) / 2.0, 20.0, 20.0);
    if consent {
        let style = c.gradient(6.0, c.accent());
        c.plate("set-speech-consent", boxr, style);
        c.icon(RectF::new(boxr.x + 3.0, boxr.y + 3.0, 14.0, 14.0), Icon::Check, c.on_accent());
    } else {
        let style = PlateStyle { ring: c.pal().hair, ..c.chip(6.0) };
        c.plate("set-speech-consent", boxr, style);
    }
    let cs = c.ts(13.5, 400, c.text_color());
    c.text((boxr.x + 30.0, agree.y + (agree.h - 13.5 * 1.3) / 2.0), m.ellipsize("У меня есть право и согласие на этот голос", agree.w - 2.0 * row::PAD - 30.0, &cs), cs);
    c.hits.push(Hit { rect: agree, action });
    let bottom = g.end(c);

    let go_w = button_width("Создать голос", Some(Icon::Spark), m);
    let go_x = r.x + r.w - go_w;
    let go_y = bottom + 12.0;
    button(c, "set-speech-clone-go", go_x, go_y, "Создать голос", Some(Icon::Spark), Tint::Accent(c.accent()[1]), Action::from(SpeechAction::CloneUpload), !ready, m);
    let hint = if !warn.is_empty() { warn } else if !ready { "Назовите голос и подтвердите согласие" } else { "" };
    let hs = c.ts(12.0, 400, c.text2());
    c.text((r.x + 2.0, go_y + (Size::M.height() - 12.0 * 1.3) / 2.0), m.ellipsize(hint, go_x - 12.0 - r.x, &hs), hs);
}

/// Sent off: what happens now, and «Готово» once it ended.
fn working(c: &mut Ctx, r: RectF, title: &str, line: &str, tone: Tone, done: bool, m: &mut dyn Measure) {
    let mut g = Group::new(c, "set-speech-working", r.x, r.y, r.w);
    let b = g.custom(c, 96.0, 0.0);
    let (icon, colors) = match (done, tone) {
        (true, Tone::Bad) => (Icon::Alert, c.input.theme.accent.danger_soft),
        (true, _) => (Icon::Check, c.input.theme.accent.mint),
        _ => (Icon::Timer, c.input.theme.accent.sky),
    };
    let ic = RectF::new(b.x + row::PAD + 4.0, b.y + (b.h - 44.0) / 2.0, 44.0, 44.0);
    c.squircle("set-speech-working-ic", ic, icon, colors);
    let tx = ic.x + 44.0 + 16.0;
    let ts = c.ts(15.0, 600, c.text_color());
    c.text((tx, b.y + 26.0), m.ellipsize(title, b.x + b.w - row::PAD - tx, &ts), ts);
    status(c, "set-speech-working", tx, b.y + 62.0, b.x + b.w - row::PAD - tx, line, tone, m);
    let bottom = g.end(c);
    if done {
        let label = if tone == Tone::Bad { "Попробовать снова" } else { "Готово" };
        let action = if tone == Tone::Bad { SpeechAction::CloneNew } else { SpeechAction::CloneCancel };
        let bw = button_width(label, None, m);
        button(c, "set-speech-working-done", r.x + r.w - bw, bottom + 12.0, label, None, Tint::Accent(c.accent()[1]), Action::from(action), false, m);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn mine(p: MinePanel<'static>) -> Scene {
        scene_of(SpeechView { providers: providers(), tabs: TABS, tab: 1, panel: SpeechPanel::Mine(p), ..Default::default() }, (1920.0, 1080.0))
    }

    #[test]
    fn the_list_shows_states_and_only_ready_voices_play_or_get_chosen() {
        let list: &'static [CloneRow<'static>] = Box::leak(Box::new([
            CloneRow { name: "Мой голос", line: "Готов", tone: Tone::Good, chosen: true, playing: false, ready: true },
            CloneRow { name: "Второй", line: "Обрабатывается…", tone: Tone::Warn, chosen: false, playing: false, ready: false },
        ]));
        let s = mine(MinePanel { list, ..Default::default() });
        let acts = actions(&s);
        assert!(acts.contains(&SpeechAction::CloneUse(0)) && acts.contains(&SpeechAction::ClonePlay(0)));
        assert!(!acts.contains(&SpeechAction::CloneUse(1)) && !acts.contains(&SpeechAction::ClonePlay(1)), "not ready yet");
        assert!(acts.contains(&SpeechAction::CloneDelete(1)) && acts.contains(&SpeechAction::CloneNew));
        assert!(texts(&s).contains(&"Обрабатывается…") && texts(&s).contains(&"М"), "its state and initial");
        let empty = mine(MinePanel::default());
        assert!(texts(&empty).contains(&"Здесь будут голоса, сделанные из ваших записей"));
    }

    #[test]
    fn each_step_of_a_new_voice_has_its_presses() {
        let step = |step| mine(MinePanel { wizard: Some(WizardView { step, error: "" }), ..Default::default() });
        let source = actions(&step(CloneStep::Source { max_s: 20 }));
        assert!(source.contains(&SpeechAction::CloneRecord) && source.contains(&SpeechAction::CloneFile) && source.contains(&SpeechAction::CloneCancel));
        let levels: &'static [f32] = Box::leak(vec![0.3; 80].into_boxed_slice());
        let rec = step(CloneStep::Recording { script: "Сегодня я записываю образец своего голоса для Navision.", elapsed: 7.4, max: 20.0, levels });
        assert!(actions(&rec).contains(&SpeechAction::CloneStop));
        assert!(texts(&rec).contains(&"0:07 / 0:20") && texts(&rec).iter().any(|t| t.starts_with("Сегодня")));
        assert!(plate(&rec, "set-speech-rec-bar-0").is_some());
        let take = |ready| actions(&step(CloneStep::Take { what: "Запись · 0:14", playing: false, name: FieldView { text: "Мой", ..Default::default() }, consent: ready, ready, warn: "" }));
        assert!(take(false).contains(&SpeechAction::CloneConsent) && !take(false).contains(&SpeechAction::CloneUpload), "no consent, no upload");
        assert!(take(true).contains(&SpeechAction::CloneUpload) && take(true).contains(&SpeechAction::CloneHear));
        assert!(take(true).contains(&SpeechAction::Caret(FieldId::CloneName, 0)));
        let done = actions(&step(CloneStep::Working { title: "Голос готов", line: "Можно читать им", tone: Tone::Good, done: true }));
        assert!(done.contains(&SpeechAction::CloneCancel) && !done.contains(&SpeechAction::CloneUpload));
        let failed = actions(&step(CloneStep::Working { title: "Не получилось", line: "Запись слишком тихая", tone: Tone::Bad, done: true }));
        assert!(failed.contains(&SpeechAction::CloneNew));
    }
}
