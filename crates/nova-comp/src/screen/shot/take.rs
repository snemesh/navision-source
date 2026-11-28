// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Taking a capture: what it shows, its flash, the file, the clipboard
//! and the thumbnail.

use crate::frame::clock::Redraw;
use super::*;

impl NovaState {
    /// ⇧⊞3: every screen, each to a file of its own; the one the user works
    /// on goes to the clipboard and the thumbnail.
    pub fn shot_screens(&mut self) {
        if self.lock.hides_desktop() {
            return;
        }
        self.shot_close();
        self.shot.countdown = None;
        let active = self.wm.desktop().active_output();
        let heads: Vec<(OutputId, String)> = self.wm.heads().iter().map(|h| (h.id, h.output.name())).collect();
        let several = heads.len() > 1;
        for (id, name) in heads {
            self.shot_take(Take::Output(id), id == active, several.then_some(name), None, None);
        }
    }


    pub(super) fn take_output(&self, take: Take) -> Option<OutputId> {
        match take {
            Take::Output(o) | Take::Region(o, _) => Some(o),
            Take::Window { id, .. } => self.wm.desktop().window(id).map(|w| w.output),
        }
    }

    /// Capture `take` with the next frame; `primary` goes to the clipboard
    /// and the thumbnail; `tag` names the screen when one capture makes
    /// several files; `reply`: a client of the control socket waits for it;
    /// `pointer`: where the pointer was when the picker opened (else it is
    /// drawn where it is), when the setting puts it on screenshots.
    pub(super) fn shot_take(&mut self, take: Take, primary: bool, tag: Option<String>, reply: Option<(u64, u32)>, pointer: Option<Pointed>) {
        let refuse = |state: &mut NovaState, why: &str| {
            if let Some((client, _)) = reply {
                state.ipc_reply(client, Message::Error { message: format!("screenshot: {why}") });
            }
        };
        if self.lock.hides_desktop() {
            return refuse(self, "the session is locked");
        }
        let Some(output) = self.take_output(take) else { return refuse(self, "nothing is there") };
        let s = self.wm.screen(output);
        let local = |r: Rect| Rect::new(r.x - s.x, r.y - s.y, r.w, r.h);
        let (flash, source) = match take {
            Take::Output(o) => (Rect::new(0.0, 0.0, s.w, s.h), Source::Output { output: o, region: None }),
            Take::Region(o, r) => {
                let Ok((size, scale)) = self.capture_output(o) else { return refuse(self, "the screen is gone") };
                let l = local(r);
                let Some(region) = capture::physical_region((l.x as f64, l.y as f64, l.w as f64, l.h as f64), scale, size) else { return refuse(self, "the area is off the screen") };
                (l, Source::Output { output: o, region: Some(region) })
            }
            Take::Window { id, shadow } => (local(self.shot_window_rect(id).unwrap_or(s)), Source::Framed { window: id, shadow }),
        };
        if !matches!(self.capture_shown(&source), Ok(true)) {
            tracing::info!(?take, "screenshot: nothing to capture there now");
            return refuse(self, "nothing to capture there now");
        }
        let job = self.shot.next_job;
        self.shot.next_job += 1;
        self.shot.pending.insert(job, Pending { output, primary, reply });
        let base = files::base_name(nova_time::local_now(), tag.as_deref());
        self.capture(capture::Request {
            source,
            cursor: self.settings.screenshots().cursor,
            pointer,
            wait_damage: false,
            session: None,
            size: None,
            target: capture::Target::Memory,
            owner: None,
            done: Box::new(move |state, result| state.shot_captured(job, flash, base, result)),
        });
    }

    /// The pixels are here: flash, and save them off the main thread.
    pub(super) fn shot_captured(&mut self, job: u64, flash: Rect, base: String, result: Result<Captured, Failure>) {
        if self.shot.held {
            self.shot_release_hover();
        }
        let rgba = match result {
            Ok(Captured { size, pixels: Some(rgba), .. }) => (size, rgba),
            Ok(_) => return self.shot_failed(job, "no pixels"),
            Err(why) => return self.shot_failed(job, &format!("{why:?}")),
        };
        let ((size, rgba), Some(pending)) = (rgba, self.shot.pending.get(&job)) else { return };
        let (output, primary, inline) = (pending.output, pending.primary, pending.reply.map(|(_, max)| max));
        self.shot.flashes.retain(|f| f.output != output);
        self.shot.flashes.push(Flash { output, rect: flash, start: Instant::now() });
        self.frame.redraw(Redraw::Shot);
        let image = (size.w.max(1) as u32, size.h.max(1) as u32);
        let shots = &self.settings.screenshots();
        let scale = self.wm.output_scale(output);
        let thumb = (primary && shots.thumbnail && !shots.editor).then(|| {
            let pic = thumb_picture(thumb_card(self.shot_zone(output), image));
            ((pic.w as f64 * scale).round().max(1.0) as u32, (pic.h as f64 * scale).round().max(1.0) as u32)
        });
        let corner = THUMB_PICTURE_RADIUS * scale as f32;
        let dir = files::folder(self.settings.screenshots().folder.as_deref());
        let Some(sender) = self.shot.saved.clone() else { return self.shot_failed(job, "no saver") };
        let job = files::Job { id: job, rgba, size: image, dir, base, thumb, corner, inline };
        let spawned = nova_panic::spawn("nova-screenshot", move || {
            let _ = sender.send(files::save(job));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "screenshot: cannot start the saver");
        }
    }

    pub(super) fn shot_failed(&mut self, job: u64, why: &str) {
        if let Some((client, _)) = self.shot.pending.remove(&job).and_then(|p| p.reply) {
            self.ipc_reply(client, Message::Error { message: format!("screenshot failed: {why}") });
        }
        tracing::warn!(why, "screenshot failed");
    }

    /// Saved: to the clipboard, and the thumbnail into the corner.
    pub(super) fn shot_saved(&mut self, saved: files::Saved) {
        let Some(pending) = self.shot.pending.remove(&saved.id) else { return };
        match &saved.path {
            Ok(path) => tracing::info!(path = %path.display(), "screenshot saved"),
            Err(err) => tracing::warn!(%err, "screenshot not saved"),
        }
        // The person's own shot clicks; an agent's looks are quiet.
        if pending.reply.is_none() && saved.path.is_ok() {
            self.ui_sound(nova_sound::Sound::Shot, 0);
        }
        // The agent that asked for it: the file, and the picture to look at.
        if let Some((client, _)) = pending.reply {
            let reply = match (&saved.path, &saved.inline) {
                (Ok(path), Some((w, h, png))) => Message::Screenshot(nova_ipc::Screenshot { path: Some(path.display().to_string()), ..nova_ipc::Screenshot::inline(*w, *h, png) }),
                (Err(err), _) => Message::Error { message: format!("screenshot not saved: {err}") },
                (Ok(_), None) => Message::Error { message: "screenshot: no picture".into() },
            };
            self.ipc_reply(client, reply);
        }
        if !pending.primary {
            return;
        }
        if self.settings.screenshots().copy && !saved.png.is_empty() {
            set_data_device_selection(&self.dh, &self.seat, vec!["image/png".into()], Arc::new(Clip::Png(saved.png)));
        }
        // «Сразу в Разметку»: the editor instead of the thumbnail (an agent's
        // capture is the agent's to show).
        if self.settings.screenshots().editor && pending.reply.is_none() {
            if let Ok(path) = &saved.path {
                log_editor(self.shot_open_editor(path, &[], log_editor));
            }
            return;
        }
        if let (Ok(path), Some((w, h, px))) = (saved.path, saved.thumb) {
            let picture = MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (w as i32, h as i32), 1, Transform::Normal, None);
            let now = Instant::now();
            self.shot.thumb = Some(Thumb { output: pending.output, path, picture, px: (w, h), image: saved.size, hover: false, copied: false, menu: false, shown: now, until: now + THUMB_STAY, leaving: None });
            self.frame.redraw(Redraw::Shot);
        }
    }

    /// «Разметка» on `path` (its app, when the editor is not installed next
    /// to the compositor); with `ai_arrows` the AI is asked at once.
    /// `answer` hears whether it started, from another thread
    /// ([`Self::shot_launch_editor`]); an error here is a refusal now.
    pub fn shot_open_editor(&mut self, path: &std::path::Path, ai_arrows: &[[f32; 4]], answer: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
        self.shot_launch_editor(path, ai_arrows, false, answer)
    }

    /// The picture is looked at and the editor started off the main thread
    /// ([`crate::fs::offload`]): the path may lie on a mount that hangs.
    pub(super) fn shot_launch_editor(&mut self, path: &std::path::Path, ai_arrows: &[[f32; 4]], ai: bool, answer: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
        if !path.is_absolute() {
            return Err(format!("{}: no such picture (the path must be absolute)", path.display()));
        }
        let path = path.to_path_buf();
        let arrows = ai_arrows.to_vec();
        let token = self.protocols.launch_token();
        let (socket, workspace) = (self.socket_name.clone(), self.wm.desktop().active_workspace() + 1);
        crate::fs::offload::run("nova-open-shot", move || {
            if !path.is_file() {
                return answer(Err(format!("{}: no such picture", path.display())));
            }
            let argv = editor_argv(&path, &arrows, ai);
            crate::programs::launch::spawn_argv(&argv, &socket, workspace, Some(&token));
            answer(Ok(()));
        })
    }
}

/// What became of an editor NovaOS opened by itself: only a log line.
pub(super) fn log_editor(result: Result<(), String>) {
    if let Err(why) = result {
        tracing::warn!(%why, "cannot open the screenshot in Разметка");
    }
}

/// The command line that opens `path` in «Разметка» (the default program
/// for pictures without it).
fn editor_argv(path: &std::path::Path, ai_arrows: &[[f32; 4]], ai: bool) -> Vec<std::ffi::OsString> {
    let editor = nova_launch::sibling("nova-shot");
    if !editor.is_file() {
        return nova_launch::open_argv(path);
    }
    let arrows = ai_arrows.iter().flat_map(|[x1, y1, x2, y2]| ["--ai-arrow".into(), format!("{x1},{y1},{x2},{y2}").into()]);
    let tool = ai.then(|| "--ai".into());
    [editor.into_os_string(), path.as_os_str().to_owned()].into_iter().chain(tool).chain(arrows).collect()
}
