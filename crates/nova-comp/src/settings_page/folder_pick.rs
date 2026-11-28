// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Другая…» of Снимки и запись экрана: Files picks a folder for the
//! screenshots or the recordings (`nova-files --pick`, or the program
//! `NOVA_FILES_PICKER` names in checks), a process of its own on a
//! thread; its answer comes back through the event loop, and Settings come
//! back to the section with the folder chosen.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_screenshot::files::Kind;
use smithay::reexports::calloop::channel;
use std::path::PathBuf;

/// The picker's window title and where it starts.
fn request(kind: Kind, from: PathBuf) -> nova_pick::Pick {
    let title = match kind {
        Kind::Shots => "Папка снимков",
        Kind::Videos => "Папка записей экрана",
    };
    nova_pick::Pick { title: title.into(), accept: Some("Выбрать".into()), folders: true, folder: Some(from), ..Default::default() }
}

impl NovaState {
    /// Files picks the folder of `kind`, starting in the one it has.
    pub(super) fn shot_choose_folder(&mut self, kind: Kind) {
        let now = match kind {
            Kind::Shots => kind.folder(self.settings.screenshots().folder.as_deref()),
            Kind::Videos => kind.folder(self.settings.recording().folder.as_deref()),
        };
        // The compositor has no WAYLAND_DISPLAY of its own: its socket is named.
        let files = nova_pick::Files::beside_me().on_display(self.socket_name.clone());
        let (tx, rx) = channel::channel::<nova_pick::Answer>();
        let watched = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let channel::Event::Msg(answer) = event {
                state.shot_folder_chosen(kind, answer);
            }
        });
        if let Err(err) = watched {
            tracing::warn!(error = %err.error, "settings: cannot wait for a folder");
            return;
        }
        let spawned = nova_panic::spawn("pick-shot-folder", move || {
            // A folder not made yet: the picker starts where it would be.
            let from = now.ancestors().find(|p| p.is_dir()).map_or_else(nova_paths::xdg::home, |p| p.to_path_buf());
            let pick = request(kind, from);
            let answer = files.run(&pick, |_| {}).unwrap_or(nova_pick::Answer::Cancelled);
            let _ = tx.send(answer);
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "settings: no thread to pick a folder");
        }
    }

    fn shot_folder_chosen(&mut self, kind: Kind, answer: nova_pick::Answer) {
        if let nova_pick::Answer::Picked { paths, .. } = answer {
            if let Some(path) = paths.into_iter().next().filter(|p| p.is_absolute()) {
                let folder = Some(path);
                match kind {
                    Kind::Shots => self.settings.screenshots_mut().folder = folder,
                    Kind::Videos => self.settings.recording_mut().folder = folder,
                }
                self.settings.save();
            }
        }
        // Back to the section: the app shows it already, else it opens there.
        if !self.ipc_watching(nova_shell_ui::SectionId::Screenshots) {
            self.open_settings_at(nova_shell_ui::settings_section::SCREENSHOTS);
        }
        self.ipc_settings_touch();
        self.frame.redraw(Redraw::Settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_asks_for_one_folder_of_its_kind() {
        let p = request(Kind::Videos, PathBuf::from("/home/u/Videos"));
        assert!(p.folders && !p.multiple);
        assert_eq!(p.title, "Папка записей экрана");
        assert_eq!(p.folder.as_deref(), Some(std::path::Path::new("/home/u/Videos")));
    }
}
