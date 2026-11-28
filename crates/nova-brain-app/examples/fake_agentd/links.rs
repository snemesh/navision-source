// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--links DIR`, session 14 found a screen recording and answers
//! with its path alone on a line — spaces in its folder's and its own
//! name — and the folder in code: the scene of a link to a file, which
//! Files shows selected in its folder (`scripts/check-brain-links`). The
//! recording is made in `DIR/Videos/Записи экрана`.

use super::*;

/// The recording's folder and file under `dir`.
pub(crate) fn paths(dir: &str) -> (String, String) {
    let folder = format!("{dir}/Videos/Записи экрана");
    let file = format!("{folder}/Запись экрана 2026-10-31 в 13.24.30.mp4");
    (folder, file)
}

pub(crate) fn with_links(w: &mut World, dir: &str) {
    let (folder, file) = paths(dir);
    if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, b"not really a video")) {
        eprintln!("fake_agentd: cannot make {file}: {e}");
        return;
    }
    w.sessions.insert(0, session(14, Provider::CLAUDE, dir, Some("claude-sonnet-4-5"), "Где запись экрана", State::Idle));
    let answer = format!("Нашёл. Запись, сделанная в 13:24, сохранилась в папку **Видео → Записи экрана**:\n\n{file}\n\nПапка целиком: `{folder}`");
    let items = vec![Item::user("Куда сохранилась запись экрана?"), agent(Event::Text { id: "l1".into(), delta: answer })];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: now_ms() + k as i64, item }).collect();
    w.journals.insert(14, journal);
}
