// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thumbnail a capture leaves: what its clicks, its buttons and its
//! menu do — open the file in «Разметка», copy it, carry it into an app
//! ([`super::drag`]), show it in Files, throw it into the trash
//! ([`super::trash`], on a thread of its own; the outcome comes back
//! through the event loop, whose channel is made with the first file thrown
//! away, and is said in a toast) — and its going away.

use crate::frame::clock::Redraw;
use super::*;
use super::trash::{Trashed, XdgTrash};

impl NovaState {
    /// A button while no picker is open: the thumbnail's, if it is over
    /// it. A right click opens its menu; a press beside an open menu closes
    /// it and goes where it went. Whether the overlay used it.
    pub(super) fn shot_thumb_button(&mut self, button: u32, pressed: bool, pos: Point<f64, Logical>) -> bool {
        if !pressed {
            if self.shot.thumb_press.take().is_some() {
                self.shot_thumb_open(false);
            }
            return std::mem::take(&mut self.shot.thumb_pressed);
        }
        let hit = self.shot_hit(pos);
        let menu = self.shot.thumb.as_ref().is_some_and(|t| t.menu);
        let in_menu = matches!(hit, Some(ShotHit::ThumbText | ShotHit::ThumbReveal | ShotHit::ThumbTrash | ShotHit::ThumbClose | ShotHit::ThumbMenu));
        if button == BTN_RIGHT && hit.is_some_and(ShotHit::on_thumb) {
            self.shot_thumb_menu(!menu);
            self.shot.thumb_pressed = true;
            return true;
        }
        if menu && !in_menu {
            self.shot_thumb_menu(false);
            // On the thumbnail the press only closes the menu; beside it, it goes on.
            self.shot.thumb_pressed = hit.is_some();
            return hit.is_some();
        }
        if button != BTN_LEFT {
            return hit.is_some();
        }
        match hit {
            Some(ShotHit::ThumbClose) => self.shot_thumb_away(),
            Some(ShotHit::Thumb) => self.shot.thumb_press = Some((pos.x, pos.y)),
            Some(ShotHit::ThumbEdit) => self.shot_thumb_open(false),
            Some(ShotHit::ThumbAi) => self.shot_thumb_open(true),
            Some(ShotHit::ThumbCopy) => self.shot_thumb_copy(),
            Some(ShotHit::ThumbText) => self.shot_thumb_text(),
            Some(ShotHit::ThumbReveal) => self.shot_thumb_reveal(),
            Some(ShotHit::ThumbTrash) => self.shot_thumb_trash(),
            Some(ShotHit::ThumbMenu) => {}
            _ => return false,
        }
        self.shot.thumb_pressed = true;
        self.frame.redraw(Redraw::Shot);
        true
    }

    /// Open or close the thumbnail's menu; while it is open the thumbnail stays.
    fn shot_thumb_menu(&mut self, open: bool) {
        if let Some(t) = &mut self.shot.thumb {
            t.menu = open;
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// A click on the thumbnail (or «Пометить»): the markup editor opens
    /// the file; `ai`: with the AI arrow as the tool (✦).
    pub(super) fn shot_thumb_open(&mut self, ai: bool) {
        let Some(t) = &self.shot.thumb else { return };
        let path = t.path.clone();
        if let Err(why) = self.shot_launch_editor(&path, &[], ai, super::take::log_editor) {
            tracing::warn!(%why, "cannot open the screenshot in Разметка");
        }
        self.shot_thumb_away();
    }

    /// «Копировать» on the thumbnail: the file to the clipboard (read off
    /// the main thread); the button shows a tick.
    pub(super) fn shot_thumb_copy(&mut self) {
        let Some(t) = &mut self.shot.thumb else { return };
        t.copied = true;
        let path = t.path.to_string_lossy().into_owned();
        if let Err(err) = self.shot_copy(None, &path, None, false) {
            tracing::warn!(%err, "screenshot: cannot copy it");
        }
    }

    /// «Показать в Файлах»: the screenshots' folder in Files.
    /// «Скопировать текст»: the picture's text to the clipboard ([`super::text`]).
    fn shot_thumb_text(&mut self) {
        let Some(path) = self.shot.thumb.as_ref().map(|t| t.path.clone()) else { return };
        self.shot_thumb_menu(false);
        self.shot_read(super::text::Reading::File(path));
    }

    fn shot_thumb_reveal(&mut self) {
        let Some(dir) = self.shot.thumb.as_ref().and_then(|t| t.path.parent().map(PathBuf::from)) else { return };
        self.open_folder_in_files(&dir);
        self.shot_thumb_away();
    }

    /// «Удалить»: the file into the trash, the thumbnail away. The clipboard
    /// keeps its copy.
    fn shot_thumb_trash(&mut self) {
        let Some(path) = self.shot.thumb.as_ref().map(|t| t.path.clone()) else { return };
        self.shot_trash(path);
        self.shot_thumb_away();
    }

    pub(super) fn shot_thumb_away(&mut self) {
        if let Some(t) = &mut self.shot.thumb {
            t.hover = false;
            t.menu = false;
            t.leaving.get_or_insert(Instant::now());
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// Throw `path` away off the main thread.
    pub(super) fn shot_trash(&mut self, path: PathBuf) {
        let Some(sender) = self.shot_trash_channel() else { return };
        let bin = self.shot.bin.clone().unwrap_or_else(|| Arc::new(XdgTrash));
        let spawned = nova_panic::spawn("nova-screenshot-trash", move || {
            let result = bin.throw(&path);
            let _ = sender.send(Trashed { path, result });
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "screenshot: cannot start throwing it away");
        }
    }

    /// The channel the outcomes come back through, made the first time.
    fn shot_trash_channel(&mut self) -> Option<channel::Sender<Trashed>> {
        if self.shot.trashed.is_none() {
            let (sender, trashed) = channel::channel();
            let inserted = self.loop_handle.insert_source(trashed, |event, _, state| {
                if let channel::Event::Msg(t) = event {
                    state.shot_trashed(t);
                }
            });
            match inserted {
                Ok(_) => self.shot.trashed = Some(sender),
                Err(err) => tracing::warn!(error = %err.error, "screenshots cannot be thrown away"),
            }
        }
        self.shot.trashed.clone()
    }

    fn shot_trashed(&mut self, t: Trashed) {
        match t.result {
            Ok(()) => {
                tracing::info!(path = %t.path.display(), "screenshot in the trash");
                self.toast("Снимок в Корзине");
            }
            Err(err) => {
                tracing::warn!(path = %t.path.display(), %err, "screenshot not thrown away");
                self.toast(format!("Снимок не удалён: {err}"));
            }
        }
    }
}
