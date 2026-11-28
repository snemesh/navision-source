// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voice of a chat from the phone (docs/phone/b2-companion.md): the companion session of one task, found or made by
//! the owner, as the desktop's window makes it when the person talks in a chat.
use super::*;

/// Asks for the voice of the task `task` on one fresh connection: `Ok(Ok(voice))`, the target `voice::claim` then takes
/// to talk about that task alone, or the owner's typed refusal (`InvalidRequest`: a session that has no voice of its
/// own — a Dispatcher is talked to itself, a voice is one already; `Unsupported`: an owner that serves no voices).
///
/// The voice is in no list (`Overview`, `Targets`): this answer is the only one that names it. Asking again is safe:
/// a task has one voice, and the owner names the same one while the task lives.
pub fn companion(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, task: &Target)
    -> Done<std::result::Result<Target, crate::ErrorCode>> {
    match call(device, signer, fresh, conn, &Intent::Companion { target: task.clone() })?.document.payload {
        Payload::Result { body: ResultBody::Companion { companion, .. }, .. } => Ok(Ok(companion)),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Err(code)),
        _ => Err(Error::Rejected("not an answer to a voice")),
    }
}
