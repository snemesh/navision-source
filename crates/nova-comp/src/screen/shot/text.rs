// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text of a screenshot to the clipboard: an area picked with ⇧⊞2 (as
//! CleanShot's «Capture Text»), or the thumbnail's picture from its menu.
//! The pixels are read by OCR ([`nova_ocr`], Tesseract in a process of its
//! own) on a thread of its own; the text comes back through the event loop
//! and is said in a toast. With no engine installed, the first time it is
//! installed through `nova-sudo` (the user allows the command, shown whole,
//! with a password) and the same pixels are read then.

use crate::frame::clock::Redraw;
use super::*;
use std::process::{Command, Stdio};

/// What to read.
pub(super) enum Reading {
    Pixels { rgba: Vec<u8>, size: (u32, u32) },
    File(PathBuf),
}

/// What a reading says, as it goes.
pub enum TextNews {
    /// No engine: it is being installed (the password dialog is up).
    Installing,
    Read(Result<nova_ocr::Page, nova_ocr::Error>),
    /// Installing failed or was refused; why.
    NotInstalled(String),
}

impl NovaState {
    /// ⇧⊞2: the area picker whose pick is read, not saved.
    pub fn shot_open_text(&mut self) {
        self.shot_open(ShotKind::Quick);
        if let Some(p) = &mut self.shot.picker {
            p.text = true;
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// The picked area's pixels, read with the next frame.
    pub(super) fn shot_read_area(&mut self, take: Take) {
        let Take::Region(output, r) = take else { return };
        let Ok((size, scale)) = self.capture_output(output) else { return self.toast("Экран пропал") };
        let s = self.wm.screen(output);
        let l = (r.x - s.x, r.y - s.y, r.w, r.h);
        let Some(region) = capture::physical_region((l.0 as f64, l.1 as f64, l.2 as f64, l.3 as f64), scale, size) else { return };
        self.capture(capture::Request {
            source: Source::Output { output, region: Some(region) },
            cursor: false,
            pointer: None,
            wait_damage: false,
            session: None,
            size: None,
            target: capture::Target::Memory,
            owner: None,
            done: Box::new(|state: &mut NovaState, result| match result {
                Ok(Captured { size, pixels: Some(rgba), .. }) => state.shot_read(Reading::Pixels { rgba, size: (size.w.max(0) as u32, size.h.max(0) as u32) }),
                _ => state.toast("Не удалось снять область"),
            }),
        });
    }

    /// Read `source` off the main thread.
    pub(super) fn shot_read(&mut self, source: Reading) {
        let Some(sender) = self.shot_text_channel() else { return };
        let may_install = !self.shot.ocr_refused;
        let spawned = nova_panic::spawn("nova-ocr", move || {
            let read = |source: &Reading| match source {
                Reading::Pixels { rgba, size } => nova_ocr::read(rgba, *size),
                Reading::File(path) => nova_ocr::read_png(path),
            };
            let mut result = read(&source);
            if result == Err(nova_ocr::Error::Missing) && may_install {
                let _ = sender.send(TextNews::Installing);
                if let Err(why) = install() {
                    let _ = sender.send(TextNews::NotInstalled(why));
                    return;
                }
                result = read(&source);
            }
            let _ = sender.send(TextNews::Read(result));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "screenshot text: cannot start reading");
        }
    }

    fn shot_text_channel(&mut self) -> Option<channel::Sender<TextNews>> {
        if self.shot.texts.is_none() {
            let (sender, news) = channel::channel();
            let inserted = self.loop_handle.insert_source(news, |event, _, state| {
                if let channel::Event::Msg(news) = event {
                    state.shot_text_news(news);
                }
            });
            match inserted {
                Ok(_) => self.shot.texts = Some(sender),
                Err(err) => tracing::warn!(error = %err.error, "screenshot text cannot be read"),
            }
        }
        self.shot.texts.clone()
    }

    fn shot_text_news(&mut self, news: TextNews) {
        match news {
            TextNews::Installing => self.toast("Ставлю распознавание текста — подтвердите паролем"),
            TextNews::NotInstalled(why) => {
                tracing::warn!(%why, "screenshot text: no engine");
                self.shot.ocr_refused = true;
                self.toast("Распознавание текста не установлено: sudo apt install tesseract-ocr tesseract-ocr-rus");
            }
            TextNews::Read(Err(nova_ocr::Error::Missing)) => self.toast("Распознавание текста не установлено: sudo apt install tesseract-ocr tesseract-ocr-rus"),
            TextNews::Read(Err(err)) => {
                tracing::warn!(%err, "screenshot text");
                self.toast("Текст не распознан");
            }
            TextNews::Read(Ok(page)) if page.is_empty() => self.toast("Текста здесь не нашлось"),
            TextNews::Read(Ok(page)) => {
                let clip = Clip::Text(page.text());
                set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), Arc::new(clip));
                self.toast(format!("Текст скопирован · {}", nova_words::count(page.lines(), ["строка", "строки", "строк"])));
            }
        }
    }
}

/// Tesseract with Russian and English, as root through `nova-sudo` (the
/// user allows it in NovaOS's dialog).
fn install() -> Result<(), String> {
    let sudo = nova_launch::sibling("nova-sudo");
    let out = Command::new(&sudo).args(nova_ocr::INSTALL).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("{}: {e}", sudo.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("refused").to_owned())
    }
}
