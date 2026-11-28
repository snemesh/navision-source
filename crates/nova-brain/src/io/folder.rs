// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's folder on the worker's thread ([`crate::gone`]): looked at on
//! the disk, which the window's thread never waits for, and the service's
//! move of the chat to another one.

use super::{Res, Worker};
use nova_agent::wire::{Message, Request};
use std::path::Path;

impl Worker {
    /// Whether chat `id`'s folder `cwd` went: the window is told either way.
    pub(super) fn gone(&mut self, id: u64, cwd: &str) -> bool {
        let gone = nova_agent::gone::missing(cwd);
        let remake = gone.then(|| nova_agent::gone::origin(Path::new(cwd), &nova_paths::xdg::home().join("projects")).is_some());
        self.send(Res::Folder { id, cwd: cwd.to_string(), remake });
        gone
    }

    /// Ask the service to move chat `id` to `cwd`; the window hears how it went.
    pub(super) fn relocate(&mut self, id: u64, cwd: String, remake: bool) {
        let moved = match self.request(Request::Relocate { id, cwd: cwd.clone(), remake }, false) {
            Ok(Message::Ok) => Ok(cwd),
            Ok(other) => Err(super::answer(other)),
            Err(why) => Err(why),
        };
        self.send(Res::Moved { id, moved });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{start, Req, Res};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    #[test]
    fn a_message_to_a_chat_whose_folder_went_stays_in_the_draft() {
        let gone = std::env::temp_dir().join(format!("nova-brain-gone-{}/wt", std::process::id()));
        // No service at all: the folder is looked at before anything is asked of it.
        // The window's waker: the worker's jobs are counted by it, and it wakes the window when they are answered.
        let woke = Arc::new(AtomicU64::new(0));
        let w = woke.clone();
        let wake: nova_jobs::Waker = Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        });
        let (reqs, res) = start("/nonexistent/nova-brain-gone.sock".into(), wake.clone(), Arc::new(AtomicU64::new(0)));
        let look = Some(gone.to_string_lossy().into_owned());
        reqs.send(Req::Say { id: 7, text: "дальше".into(), attachments: vec![], follow: Default::default(), aside: None, look: look.clone() }).unwrap();
        nova_jobs::rest(&wake);
        assert!(matches!(res.try_recv().unwrap(), Res::Folder { id: 7, remake: Some(false), .. }), "gone, from no repository");
        assert!(matches!(res.try_recv().unwrap(), Res::Unsent { text, .. } if text == "дальше"), "back to the draft");
        // A phrase said by voice comes back as one, not into the draft.
        reqs.send(Req::Phrase { id: 7, text: "и ещё".into(), attachments: vec![], follow: Default::default(), look }).unwrap();
        nova_jobs::rest(&wake);
        assert!(matches!(res.try_recv().unwrap(), Res::Folder { id: 7, .. }));
        assert!(matches!(res.try_recv().unwrap(), Res::PhraseUnsent { text, .. } if text == "и ещё"), "a phrase unsent");
        let here = std::env::temp_dir().to_string_lossy().into_owned();
        reqs.send(Req::Look { id: 7, cwd: here }).unwrap();
        nova_jobs::rest(&wake);
        assert!(matches!(res.try_recv().unwrap(), Res::Folder { id: 7, remake: None, .. }), "there");
        assert!(woke.load(Ordering::Relaxed) >= 3, "the window is woken for each answer");
    }
}
