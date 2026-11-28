// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда»: the chat leaves the list or the archive and its
//! journal; one in a worktree keeps it, as the service keeps work found
//! nowhere else, so the note's «Оставлено» shows too.

use super::World;
use nova_agent::{
    erase::Erased,
    reclaim::{Kind, Spared},
    wire::Message,
    worktree::Tree,
};

pub fn delete(w: &mut World, id: u64) -> Message {
    let open = w.sessions.iter().position(|s| s.id == id);
    let info = match open {
        Some(at) => w.sessions.remove(at),
        None => match w.archived.iter().position(|s| s.id == id) {
            Some(at) => w.archived.remove(at),
            None => return Message::Error { message: format!("no session {id}") },
        },
    };
    w.journals.remove(&id);
    let kept = Tree::of(std::path::Path::new(&info.cwd))
        .map(|t| Spared { kind: Kind::Worktree, path: t.path.to_string_lossy().into_owned(), branch: Some(t.branch()), why: "1 коммит есть только здесь".into() })
        .into_iter()
        .collect();
    let removed = vec![format!("~/.local/state/nova/agents/{id}.jsonl")];
    Message::Deleted { report: Box::new(Erased { id, title: info.title, removed, kept, freed: 1_480_000 }) }
}
