// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What can change without a restart of NovaOS: the theme (the tokens file
//! it started with, `--tokens`) and the user's rules of «Программы»
//! (`apps.json`). Asked by the control socket ([`nova_ipc::Request::Reload`],
//! `nova-ctl reload`) — what `scripts/apply-release` sends when a new
//! release changed only such data, as niri reads its config again when the
//! file changes. The files are read on a thread of their own and put in use
//! on the loop; a broken tokens file leaves the theme in use and says why.
//! Nothing watches the files: it is read when asked, and costs nothing else.

use crate::{programs::apps::store::RuleStore, state::NovaState};
use nova_ipc::Message;
use smithay::reexports::calloop::channel;
use std::path::PathBuf;

/// The news channel of reads under way.
#[derive(Default)]
pub struct Reloads {
    news: Option<channel::Sender<Read>>,
}

/// What a read found, for the client that asked.
pub struct Read {
    client: u64,
    theme: Result<nova_theme::Theme, String>,
    rules: Vec<crate::programs::apps::rules::Rule>,
}

impl NovaState {
    /// Read the theme and the rules again for control socket client
    /// `client`, which hears once they are in use.
    pub fn reload(&mut self, client: u64) -> Result<(), String> {
        let sender = self.reload_channel().ok_or("cannot hear back from a reader")?;
        let tokens: PathBuf = self.shell.tokens().clone();
        nova_panic::spawn("nova-reload", move || {
            let theme = nova_theme::Theme::load(&tokens).map_err(|err| format!("{}: {err}", tokens.display()));
            let rules = crate::programs::apps::store::JsonFile::new().load();
            let _ = sender.send(Read { client, theme, rules });
        })
        .map(drop)
        .map_err(|err| format!("no thread to read with: {err}"))
    }

    fn reload_channel(&mut self) -> Option<channel::Sender<Read>> {
        if let Some(sender) = &self.shell.reloads().news {
            return Some(sender.clone());
        }
        let (sender, news) = channel::channel();
        let inserted = self.loop_handle.insert_source(news, |event, _, state| {
            if let channel::Event::Msg(read) = event {
                state.reloaded(read);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "reload: cannot hear back from a reader");
            return None;
        }
        self.shell.reloads_mut().news = Some(sender.clone());
        Some(sender)
    }

    /// Put what was read in use: the rules always, the theme when it read.
    fn reloaded(&mut self, read: Read) {
        self.shell.manage_mut().rules_mut().set_user(read.rules);
        self.scan_apps();
        let reply = match read.theme {
            Ok(mut theme) => {
                theme.choose_wallpaper(self.settings.wallpaper());
                *self.shell.base_mut() = theme;
                self.apply_look();
                tracing::info!(tokens = %self.shell.tokens().display(), "theme and app rules read again");
                Message::Ok
            }
            Err(why) => {
                tracing::warn!(%why, "reload: the tokens do not read; the theme in use stays");
                Message::Error { message: format!("the theme in use stays: {why}") }
            }
        };
        self.ipc_reply(read.client, reply);
    }
}
