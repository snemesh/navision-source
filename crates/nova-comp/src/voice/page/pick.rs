// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A voice sample picked as a file: Files is the picker (`nova-files
//! --pick`, or the program `NOVA_FILES_PICKER` names in checks), a process
//! of its own on a thread; its answer comes back through the event loop.
//! Settings stand aside while it shows, and come back with the answer.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use smithay::reexports::calloop::channel;

impl NovaState {
    /// Files picks a sample; Settings stand aside until it answers.
    pub(super) fn speech_pick_file(&mut self) {
        // The compositor has no WAYLAND_DISPLAY of its own: its socket is named.
        let files = nova_pick::Files::beside_me().on_display(self.socket_name.clone());
        let pick = nova_pick::Pick {
            title: "Образец голоса".into(),
            accept: Some("Выбрать".into()),
            filters: vec![nova_pick::Filter { name: "Звук".into(), globs: ["*.wav", "*.mp3", "*.flac", "*.ogg", "*.oga", "*.opus", "*.m4a"].map(String::from).to_vec() }],
            filter: Some(0),
            folder: Some(nova_paths::xdg::home()),
            ..Default::default()
        };
        let (tx, rx) = channel::channel::<nova_pick::Answer>();
        let watched = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(answer) = event {
                state.speech_picked(answer);
            }
        });
        if watched.is_err() {
            return;
        }
        let spawned = nova_panic::spawn("pick-sound", move || {
            let answer = files.run(&pick, |_| {}).unwrap_or(nova_pick::Answer::Cancelled);
            let _ = tx.send(answer);
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "settings: no thread to pick a sound");
        }
        self.voice.page.picking = true;
    }

    fn speech_picked(&mut self, answer: nova_pick::Answer) {
        self.voice.page.picking = false;
        // Back to Голос: the app shows it already, else it opens there.
        if !self.ipc_watching(nova_shell_ui::SectionId::Speech) {
            self.open_settings_at(nova_shell_ui::settings_section::SPEECH);
        }
        if let nova_pick::Answer::Picked { paths, .. } = answer {
            if let (Some(path), Some(w)) = (paths.first(), self.voice.page.wizard.as_mut()) {
                w.picked(&path.display().to_string());
            }
        }
        self.frame.redraw(Redraw::Voice);
    }
}
