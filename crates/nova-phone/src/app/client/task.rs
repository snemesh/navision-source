// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task action from the phone (the desktop task menu, docs/phone/b2-manage.md): archive, restore, snooze, stop,
//! rename — one intent with a delivery id on one fresh connection, each proven by the request key.
use super::*;

/// What the person does to a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// «В архив», with everything under it; a tree at work only `with_work` (after [`Acted::AtWork`]).
    Archive { with_work: bool },
    /// «Вернуть» a task of a verified `Archived` answer.
    Restore,
    /// «Отложить» until `until` (Unix ms); `None`: back now.
    Snooze { until: Option<u64> },
    /// «Стоп»: the running turn ends.
    Stop,
    /// «Переименовать».
    Rename { title: String },
}

/// How an action ended without a transport failure.
#[derive(Debug, PartialEq, Eq)]
pub enum Acted {
    /// The owner's signed receipt: `Accepted`, `Conflict` or `Uncertain`.
    Receipt(Outcome),
    /// Nothing was archived: in the tree of `going` sessions these work. Ask the person, then archive again
    /// `with_work` (the same `message` may be used: nothing was reserved).
    AtWork { going: u32, working: Vec<Working> },
    /// The owner refused this action (`Forbidden`: not a task of that project, …).
    Owner(crate::ErrorCode),
}

impl Action {
    fn intent(self, target: Target, message: [u8; 16]) -> Intent {
        match self {
            Self::Archive { with_work } => Intent::Archive { target, message, with_work },
            Self::Restore => Intent::Restore { target, message },
            Self::Snooze { until } => Intent::Snooze { target, message, until },
            Self::Stop => Intent::Stop { target, message },
            Self::Rename { title } => Intent::Rename { target, message, title },
        }
    }
}

/// Does `action` to the task `target` on one fresh connection, proven by the request key (an archive too, as one
/// click on the desktop). A transport failure after the proof leaves the outcome unknown: call again with the SAME
/// `message`, never a new one.
pub fn act(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, target: &Target, action: Action,
    message: [u8; 16]) -> Done<Acted> {
    let intent = action.intent(target.clone(), message);
    match answered(device, signer, fresh, conn, &intent, None)?.document.payload {
        Payload::Receipt { outcome, .. } => Ok(Acted::Receipt(outcome)),
        Payload::Result { body: ResultBody::AtWork { going, working, .. }, .. } => Ok(Acted::AtWork { going, working }),
        Payload::Result { body: ResultBody::Error(code), .. } => Ok(Acted::Owner(code)),
        _ => Err(Error::Rejected("not an answer to a task action")),
    }
}
