// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Requests whose answer needs the file system: a folder shown in Files, a
//! picture opened in «Разметка», a program started in an agent's cage. The
//! path is looked at (and the program started) on a thread of its own
//! ([`crate::fs::offload`]), and the reply comes from there through the
//! replies channel: a path on a mount that hangs keeps only its own client
//! waiting, never the compositor.

use super::{handlers::Answer, reply::Reply};
use crate::state::NovaState;
use nova_ipc::Message;
use std::path::{Path, PathBuf};

impl NovaState {
    /// Show `path` in Files (its own app): started, or brought forward
    /// with the folder if it is open; an error when it is not a folder.
    pub(super) fn ipc_open_folder(&mut self, id: u64, path: String) -> Answer {
        let token = self.protocols.launch_token();
        let (socket, workspace) = (self.socket_name.clone(), self.wm.desktop().active_workspace() + 1);
        self.reply_off_thread(id, "nova-open-folder", move |answer| {
            if !Path::new(&path).is_dir() {
                return answer(Err(format!("{path} is not a folder")));
            }
            crate::programs::launch::spawn_argv(&crate::state::files_argv(Path::new(&path)), &socket, workspace, Some(&token));
            answer(Ok(()));
        })
    }

    /// «Разметка» on the picture at `path` ([`NovaState::shot_open_editor`]).
    pub(super) fn ipc_open_shot(&mut self, id: u64, path: &Path, ai_arrows: &[[f32; 4]]) -> Answer {
        let (path, arrows): (PathBuf, Vec<_>) = (path.to_path_buf(), ai_arrows.to_vec());
        self.reply_from(id, |state, answer| state.shot_open_editor(&path, &arrows, answer))
    }

    /// `command` in the agent's cage ([`NovaState::spawn_for_agent`]).
    pub(super) fn ipc_spawn_for_agent(&mut self, id: u64, command: &str) -> Answer {
        self.reply_from(id, |state, answer| state.spawn_for_agent(command, answer))
    }

    /// Client `id`'s reply is what `work` answers on a thread of its own.
    fn reply_off_thread(&mut self, id: u64, name: &str, work: impl FnOnce(Done) + Send + 'static) -> Answer {
        self.reply_from(id, |_, answer| crate::fs::offload::run(name, move || work(answer)))
    }

    /// Client `id`'s reply comes when `start`'s work answers; an error
    /// from `start` itself is the reply now.
    fn reply_from(&mut self, id: u64, start: impl FnOnce(&mut NovaState, Done) -> Result<(), String>) -> Answer {
        let Some(replies) = self.ipc.replies.clone() else {
            return Answer::error("the control socket cannot answer later");
        };
        // A panic in the work drops it unsent: the client gets an error.
        let reply = Reply::new(replies, id, "the request");
        let answer: Done = Box::new(move |result| reply.send(result.map_or_else(|message| Message::Error { message }, |()| Message::Ok)));
        Answer::later(start(self, answer))
    }
}

/// How work off the main thread says how it went.
type Done = Box<dyn FnOnce(Result<(), String>) + Send>;
