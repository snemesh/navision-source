// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a session's thread was last told of its instructions, so that a launch that goes on with it in a CLI that keeps
//! its first ones hears what changed, once ([`nova_agent::renew`], #1800). The adapter compares and tells, as it has the
//! instructions final; the service keeps the record in the session's folder (`<id>/renewed.json`, erased with it): read
//! by the preparing executor into [`Config::held`] ([`hold`]), written on the writer thread when the adapter says the
//! thread has them ([`Event::Instructed`]). Until then the record stays as it was: a launch that failed to tell tells
//! again. The CLI's own compaction ([`Event::Compacted`]) may leave out what was told after the thread began (Codex
//! 0.164 keeps a client's developer messages over it only behind `retain_client_developer_messages`, off): the record
//! is forgotten then, and the next launch tells the instructions whole, into a context that was just made small.

use super::Hub;
use nova_agent::{renew::Held, Config, Event};
use std::path::{Path, PathBuf};

/// The record's file in the session's folder, beside its `out/` and `files/` (not a `<id>.json` of its own, which the
/// store would read as a session).
pub(super) fn file(journal: &Path) -> PathBuf {
    journal.with_extension("").join("renewed.json")
}

/// Give a launch that goes on, in a CLI that keeps its thread's first instructions, what the thread was last told, by
/// the record at `path`. Read on the preparing executor.
pub(super) fn hold(config: &mut Config, path: &Path) {
    let keeps = nova_agent::providers::get(config.provider).is_some_and(|a| !a.renews_instructions());
    if keeps && config.resume.is_some() && !config.aside {
        config.held = read(path);
    }
}

fn read(path: &Path) -> Option<Held> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).inspect_err(|err| tracing::warn!(%err, path = %path.display(), "a broken record of instructions")).ok()
}

impl Hub {
    /// Session `id`'s CLI said `event`: when it is [`Event::Instructed`], keep what the thread has now, and say the
    /// event goes no further (the service's alone); after its compaction, forget it.
    pub(super) fn instructed(&mut self, id: u64, event: &Event) -> bool {
        let Some(slot) = self.sessions.get(&id) else { return matches!(event, Event::Instructed(_)) };
        let path = file(&slot.journal.path());
        let held = match event {
            Event::Instructed(held) => held.clone(),
            Event::Compacted => {
                self.store.after(move || match std::fs::remove_file(&path) {
                    Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                        tracing::warn!(%err, path = %path.display(), "cannot forget what the thread was told")
                    }
                    _ => {}
                });
                return false;
            }
            _ => return false,
        };
        self.store.after(move || {
            let written = serde_json::to_vec(&held).map_err(std::io::Error::from).and_then(|bytes| {
                path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
                nova_paths::file::write_atomic(&path, &bytes)
            });
            // Not kept: the next launch tells the thread again, nothing worse.
            if let Err(err) = written {
                tracing::warn!(%err, path = %path.display(), "cannot keep what the thread was told");
            }
        });
        true
    }
}

#[cfg(test)]
mod tests;
