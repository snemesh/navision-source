// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Снимки и запись экрана: the folders shots and recordings go
//! to, their delays, what follows a shot, how a recording is made and the
//! frames kept beside it for agents.

use super::*;
use nova_settings::{RecordModel, FRAMES_EVERY, FRAMES_SIZES, REC_CODECS, REC_FPS, REC_SOUNDS, SHOT_TIMERS};

/// Снимки и запись экрана in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Снимки и запись"
    }
    fn words(&self) -> &'static str {
        "скриншот снимки запись экрана видео screenshots screenshot screencast recording"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Снимки и запись экрана", "⇧ Super 3 — экран, 4 — область, 5 — панель снимков и записи")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::ShotScreen, a.rose)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Папка снимков", "Задержка", "В буфер обмена", "Миниатюра в углу", "Курсор на снимках", "Папка записей", "Звук", "Кадров в секунду", "Кадры для агентов"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        sample_model().into()
    }
}

#[cfg(test)]
fn sample_model() -> ShotsModel {
    let folders = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    let record = RecordModel { folders: folders(&["Видео", "Снимки экрана", "Рабочий стол", "Другая…"]), path: "~/Videos/Записи экрана".into(), fps: 1, cursor: true, frames: true, ..Default::default() };
    ShotsModel { folders: folders(&["Снимки экрана", "Рабочий стол", "Загрузки", "Другая…"]), path: "~/Pictures/Снимки экрана".into(), copy: true, thumbnail: true, record, ..Default::default() }
}

/// How the delays read.
const TIMERS: [&str; SHOT_TIMERS.len()] = ["Нет", "5 с", "10 с"];
const FPS: [&str; REC_FPS.len()] = ["30", "60"];
const EVERY: [&str; FRAMES_EVERY.len()] = ["1 с", "2 с", "5 с"];
const SIZES: [&str; FRAMES_SIZES.len()] = ["640", "1280", "1920"];

impl PageAction for ShotAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        drawn(Role::Radio, "Вариант")
    }
}

impl From<ShotsModel> for SettingsView<'_> {
    fn from(v: ShotsModel) -> Self {
        SettingsView::new(section::SCREENSHOTS, v)
    }
}

impl Body for ShotsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// A row of segments `labels`, `chosen` lit, each doing `action(i)`.
fn choice<'x>(id: &'x str, title: &'x str, sub: &'x str, labels: &[&'x str], chosen: usize, action: &'x dyn Fn(usize) -> Action) -> Row<'x> {
    Row::new(id, title, sub, Trail::Segments { items: one_of(labels, chosen), tint: Tint::Clear, checks: false, action })
}

fn section(c: &mut Ctx, v: &ShotsModel, area: RectF, m: &mut dyn Measure) {
    let (mx, mw) = (area.x, area.w);
    let mut g = Group::new(c, "set-shot-folder-group", mx, area.y, mw);
    let folders: Vec<&str> = v.folders.iter().map(String::as_str).collect();
    let folder = |i| ShotAction::Folder(i).into();
    g.row(c, choice("set-shot-folder", "Папка снимков", &v.path, &folders, v.folder, &folder).icon(Icon::Folder, c.input.theme.accent.sky), m);
    let timer = |i| ShotAction::Timer(i).into();
    g.row(c, choice("set-shot-timer", "Задержка", "Перед снимком из панели ⇧⊞5, со счётом на экране", &TIMERS, v.timer, &timer), m);
    let y = g.end(c);
    let y = c.group_title(mx, y + row::GROUP_GAP, "После снимка");
    let mut g = Group::new(c, "set-shot-group", mx, y, mw);
    for (k, (key, t, sub, on)) in [
        (SettingKey::ShotCopy, "В буфер обмена", "Снимок сразу можно вставить", v.copy),
        (SettingKey::ShotThumbnail, "Миниатюра в углу", "Её можно перетащить в окно", v.thumbnail),
        (SettingKey::ShotEditor, "Сразу в Разметку", "Без миниатюры", v.editor),
        (SettingKey::ShotCursor, "Курсор на снимках", "Там, где он стоял при нажатии", v.cursor),
    ]
    .into_iter()
    .enumerate()
    {
        g.row(c, Row::new(&format!("set-shot-{k}"), t, sub, Trail::Switch(on, Action::Toggle(key))), m);
    }
    let y = g.end(c);
    recording(c, &v.record, mx, y, mw, m);
}

/// Запись экрана and Кадры для агентов, from `y`.
fn recording(c: &mut Ctx, r: &RecordModel, mx: f32, y: f32, mw: f32, m: &mut dyn Measure) {
    let y = c.group_title(mx, y + row::GROUP_GAP, "Запись экрана");
    let mut g = Group::new(c, "set-rec-group", mx, y, mw);
    let folders: Vec<&str> = r.folders.iter().map(String::as_str).collect();
    let folder = |i| ShotAction::RecFolder(i).into();
    g.row(c, choice("set-rec-folder", "Папка записей", &r.path, &folders, r.folder, &folder).icon(Icon::Film, c.input.theme.accent.rose), m);
    let sound = |i| ShotAction::RecSound(i).into();
    g.row(c, choice("set-rec-sound", "Звук", "Его же можно сменить в панели ⇧⊞5", &REC_SOUNDS, r.sound, &sound), m);
    let timer = |i| ShotAction::RecTimer(i).into();
    g.row(c, choice("set-rec-timer", "Задержка перед записью", "Счёт на экране, чтобы успеть убрать руку с клавиш", &TIMERS, r.timer, &timer), m);
    let fps = |i| ShotAction::RecFps(i).into();
    g.row(c, choice("set-rec-fps", "Кадров в секунду", "60 — плавно, 30 — файл меньше", &FPS, r.fps, &fps), m);
    let codecs: Vec<&str> = REC_CODECS.iter().map(|(_, label)| *label).collect();
    let codec = |i| ShotAction::RecCodec(i).into();
    g.row(c, choice("set-rec-codec", "Сжатие", "H.264 открывается везде, HEVC — файл меньше; «Авто» берёт HEVC для 4K", &codecs, r.codec, &codec), m);
    g.row(c, Row::new("set-rec-cursor", "Курсор на записи", "Указатель виден на видео", Trail::Switch(r.cursor, Action::Toggle(SettingKey::RecCursor))), m);
    let y = g.end(c);
    let y = c.group_title(mx, y + row::GROUP_GAP, "Кадры для агентов");
    let mut g = Group::new(c, "set-frames-group", mx, y, mw);
    let keep = Row::new("set-frames", "Сохранять кадры рядом с видео", "Папка «… — для агентов»: редкие кадры и timeline.md, чтобы агент мог посмотреть запись", Trail::Switch(r.frames, Action::Toggle(SettingKey::RecFrames)));
    g.row(c, keep, m);
    if r.frames {
        let every = |i| ShotAction::FramesEvery(i).into();
        g.row(c, choice("set-frames-every", "Кадр не чаще чем раз в", "Только когда на экране что-то менялось", &EVERY, r.every, &every), m);
        let size = |i| ShotAction::FramesSize(i).into();
        g.row(c, choice("set-frames-size", "Размер кадра", "По длинной стороне, в точках", &SIZES, r.size, &size), m);
    }
    g.end(c);
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    #[test]
    fn the_page_sets_the_recording_and_the_frames_for_agents() {
        let t = theme();
        let view = Page.sample();
        // A window tall enough for the whole page: nothing scrolled away.
        let s = crate::build_settings(&ShellInput { settings: Some(&view), ..input(&t, &[]) }, (900.0, 1800.0), 800.0, Default::default(), &mut Mono);
        for a in [ShotAction::Folder(3), ShotAction::Timer(2), ShotAction::RecFolder(3), ShotAction::RecSound(3), ShotAction::RecTimer(1), ShotAction::RecFps(0), ShotAction::RecCodec(2), ShotAction::FramesEvery(2), ShotAction::FramesSize(2)] {
            assert!(s.hits.iter().any(|h| h.action == a.into()), "{a:?}");
        }
        for key in [SettingKey::RecCursor, SettingKey::RecFrames] {
            assert!(s.hits.iter().any(|h| h.action == Action::Toggle(key)), "{key:?}");
        }
        assert!(texts(&s).contains(&"~/Videos/Записи экрана"));
        let frames = plate(&s, "set-frames-group").unwrap();
        let rec = plate(&s, "set-rec-group").unwrap();
        assert!(rec.y + rec.h < frames.y, "the frames under the recording");
    }

    #[test]
    fn the_frames_settings_show_only_while_they_are_kept() {
        let t = theme();
        let mut model = sample_model();
        model.record.frames = false;
        let view = SettingsView::from(model);
        let s = crate::build_settings(&ShellInput { settings: Some(&view), ..input(&t, &[]) }, (900.0, 1800.0), 800.0, Default::default(), &mut Mono);
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::RecFrames)));
        assert!(!s.hits.iter().any(|h| h.action == ShotAction::FramesEvery(0).into()));
    }
}
