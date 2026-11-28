// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Снимки и запись экрана: the folders shots and recordings go
//! to, their delays, what follows a shot, how a recording is made.

use super::Page;
use crate::settings::index_of;
use crate::state::NovaState;
use nova_screenshot::files::Kind;
use nova_settings::{RecordModel, SectionModel, FRAMES_EVERY, FRAMES_SIZES, REC_CODECS, REC_FPS, SHOT_TIMERS};
use nova_shell_ui::settings::{ShotAction, ShotsModel};

pub(super) struct Screenshots;

impl Page for Screenshots {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let (shots, rec) = (state.settings.screenshots(), state.settings.recording());
        let (folders, folder, path) = Kind::Shots.choice(shots.folder.as_deref());
        let (rec_folders, rec_folder, rec_path) = Kind::Videos.choice(rec.folder.as_deref());
        let record = RecordModel {
            folders: rec_folders,
            folder: rec_folder,
            path: rec_path,
            sound: index_of(&crate::screen::screencast::SOUNDS, &crate::screen::screencast::sound_of(&shots.sound)),
            timer: index_of(&SHOT_TIMERS, &rec.timer),
            fps: index_of(&REC_FPS, &rec.fps),
            codec: rec.codec_index(),
            cursor: rec.cursor,
            frames: rec.frames,
            every: index_of(&FRAMES_EVERY, &rec.frames_every),
            size: index_of(&FRAMES_SIZES, &rec.frames_size),
        };
        let timer = index_of(&SHOT_TIMERS, &shots.timer);
        // No disk: the folder is worked out from the settings and the cached user-dirs.
        let dir = Kind::Shots.folder(shots.folder.as_deref()).to_string_lossy().into_owned();
        let (copy, thumbnail, editor, cursor) = (shots.copy, shots.thumbnail, shots.editor, shots.cursor);
        ShotsModel { folders, folder, path, dir, copy, thumbnail, editor, cursor, timer, record }.into()
    }
}

pub(super) fn act(state: &mut NovaState, a: ShotAction) {
    let s = &mut state.settings;
    match a {
        // Past the presets: «Другая…», chosen in Files.
        ShotAction::Folder(i) => match Kind::Shots.preset(i) {
            Some(folder) => s.screenshots_mut().folder = folder,
            None => return state.shot_choose_folder(Kind::Shots),
        },
        ShotAction::RecFolder(i) => match Kind::Videos.preset(i) {
            Some(folder) => s.recording_mut().folder = folder,
            None => return state.shot_choose_folder(Kind::Videos),
        },
        ShotAction::Timer(i) => s.screenshots_mut().timer = pick(&SHOT_TIMERS, i, s.screenshots().timer),
        ShotAction::RecTimer(i) => s.recording_mut().timer = pick(&SHOT_TIMERS, i, s.recording().timer),
        ShotAction::RecFps(i) => s.recording_mut().fps = pick(&REC_FPS, i, s.recording().fps),
        ShotAction::FramesEvery(i) => s.recording_mut().frames_every = pick(&FRAMES_EVERY, i, s.recording().frames_every),
        ShotAction::FramesSize(i) => s.recording_mut().frames_size = pick(&FRAMES_SIZES, i, s.recording().frames_size),
        ShotAction::RecCodec(i) => match REC_CODECS.get(i) {
            Some((name, _)) => s.recording_mut().codec = (*name).into(),
            None => return,
        },
        ShotAction::RecSound(i) => match crate::screen::screencast::SOUNDS.get(i) {
            Some(&sound) => s.screenshots_mut().sound = crate::screen::screencast::sound_name(sound),
            None => return,
        },
    }
    s.save();
}

/// Option `i` of `list`, or `now` when there is none.
fn pick(list: &[u32], i: usize, now: u32) -> u32 {
    list.get(i).copied().unwrap_or(now)
}
