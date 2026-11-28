// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the Files window asks of the shell (open, edit, the clipboard, a
//! terminal, «Спросить»), and what the clipboard brings back for a paste
//! of files (drops are `drag`'s).

use super::FilesWindow;
use nova_app::{Cx, Pasted};
use nova_files::Effect;

impl FilesWindow {
    pub(super) fn effect(&mut self, cx: &mut Cx, effect: Option<Effect>) {
        let Some(effect) = effect else { return };
        match effect {
            // Picking: a file opened is a file picked.
            Effect::Open(path) | Effect::Edit(path) if self.pick.is_some() => self.picked_file(cx, path),
            Effect::Open(path) => cx.launch(nova_launch::open_argv(&path)),
            Effect::Edit(path) => match nova_launch::edit_argv(&nova_launch::terminal(), &path) {
                Some(argv) => cx.launch(argv),
                None => self.app.toast("Не задан терминал для редактора"),
            },
            Effect::Terminal(dir) => match nova_launch::shell_argv(&nova_launch::terminal(), &dir) {
                Some(argv) => cx.launch(argv),
                None => self.app.toast("Не задан терминал"),
            },
            Effect::Clipboard(text) => cx.copy(text),
            Effect::Paste => cx.paste(),
            Effect::CopyFiles { paths, cut } => cx.copy_files(paths, cut),
            // The answer comes to `pasted_any`.
            Effect::PasteFiles => cx.paste_any(),
            // "Спросить": a new Помощник chat in the folder shown, with the
            // question typed in for the user to finish or send. Помощник
            // lives in the compositor.
            Effect::Ask(question) => {
                let cwd = self.app.panes[self.app.active].cwd.to_string_lossy().into_owned();
                let (errors, waker) = (self.errors.0.clone(), self.waker.clone());
                let spawned = std::thread::Builder::new().name("ask-assistant".into()).spawn(move || {
                    let asked = nova_ipc::Client::connect().and_then(|mut c| c.act(&nova_ipc::Request::Ask { question, cwd: Some(cwd) }));
                    if let Err(err) = asked {
                        tracing::warn!(%err, "cannot ask Помощник");
                        let _ = errors.send("Помощник недоступен".into());
                        waker();
                    }
                });
                if let Err(err) = spawned {
                    tracing::warn!(%err, "no thread to ask Помощник");
                }
            }
        }
    }

    /// What the clipboard held: text for the field with the keys, else
    /// files, a picture or paths pasted into the folder shown.
    pub(super) fn pasted_any(&mut self, cx: &mut Cx, pasted: Pasted) {
        match pasted {
            Pasted::Text(text) if self.typing() => self.app.insert(&text),
            Pasted::Text(text) => self.app.pasted_text(&text),
            Pasted::Files { paths, cut } => self.app.pasted_files(paths, cut),
            Pasted::Image { mime, bytes } => self.app.pasted_image(&mime, bytes),
        }
        cx.redraw();
    }
}
