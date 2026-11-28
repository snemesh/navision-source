// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's desktop held by a dispatcher's lease ([`nova_agent::user_desk`])
//! rather than by the user's click in the consent window: the tools ask
//! NovaOS again before each step on it (`Request::UserDesk` with `lent`),
//! and NovaOS asks `nova-agentd`. A lease ended — its time, the user's
//! «Забрать», the autopilot off, the consent taken back — sends the tools
//! back to the testing desktop before that step is made. What is kept here
//! is only what to say; whether the lease still holds is never this
//! process's word (`docs/shell/agent-desk.md`, «Допуск по согласию»).

use crate::host::{set_target, target, Target};
use nova_ipc::{Error, Message, Request};
use std::sync::Mutex;

/// The lease the tools act on the user's desktop by, if they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub task: u64,
    pub until: i64,
    pub why: String,
}

static HELD: Mutex<Option<Lease>> = Mutex::new(None);

/// The desktop switches: never held back by a lease that ended.
const SWITCHES: [&str; 4] = ["desk_use", "desk_open", "desk_close", "desk_status"];

/// The tools hold the user's desktop by `lease` (`None`: by the user's click, nothing to check).
pub fn hold(lease: Option<Lease>) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = lease;
}

/// What the tools hold the user's desktop by now.
pub fn held() -> Option<Lease> {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What NovaOS answered to `desk_use("user")`: lent by a lease, or by the user.
pub fn lent_by(reply: Message) -> Result<Option<Lease>, Error> {
    match reply {
        Message::Ok => Ok(None),
        Message::UserDeskLent { task, until, why } => Ok(Some(Lease { task, until, why })),
        other => Err(Error::Protocol(format!("unexpected reply {other:?}"))),
    }
}

/// Before tool `name`: while the tools work on the user's desktop by a
/// lease, NovaOS says whether it still holds (`ask`); a lease that ended
/// sends them back to the testing desktop and refuses this step.
pub fn check(name: &str, ask: impl FnOnce(&Request) -> Result<Message, Error>) -> Option<Result<(), String>> {
    if SWITCHES.contains(&name) || target() != Target::User {
        return None;
    }
    let lease = held()?;
    let req = Request::UserDesk { why: lease.why.clone(), lent: true };
    match ask(&req).map(lent_by) {
        // A NovaOS nobody sits at lends without asking; a lease renewed tells its new time.
        Ok(Ok(Some(renewed))) => {
            hold(Some(renewed));
            None
        }
        Ok(Ok(None)) => None,
        Ok(Err(err)) | Err(err) => {
            set_target(Target::Automatic);
            hold(None);
            Some(Err(format!(
                "The dispatcher's lease on the user's desktop is over ({}): the tools are back on your testing desktop and this \
                 step was not made. Go on there; if the work still needs the user's own desktop, desk_use(\"user\") asks the user.",
                crate::host::nova(err)
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_is_checked_before_each_step_and_its_end_sends_the_tools_back() {
        let _alone = crate::host::one_test_on_the_switch();
        let before = target();
        let lease = Lease { task: 7, until: 10, why: "закрыть окно".into() };
        assert_eq!(lent_by(Message::Ok).unwrap(), None, "the user's click");
        assert_eq!(lent_by(Message::UserDeskLent { task: 7, until: 10, why: "закрыть окно".into() }).unwrap(), Some(lease.clone()));
        set_target(Target::User);
        hold(None);
        assert_eq!(check("click", |_| panic!("lent by the user's click: nothing to ask")), None);
        hold(Some(lease.clone()));
        assert_eq!(check("desk_use", |_| panic!("switching away is never held")), None);
        let mut asked = None;
        assert_eq!(check("click", |req| { asked = Some(req.clone()); Ok(Message::UserDeskLent { task: 7, until: 20, why: "закрыть окно".into() }) }), None);
        assert_eq!(asked, Some(Request::UserDesk { why: "закрыть окно".into(), lent: true }));
        assert_eq!(held().map(|l| l.until), Some(20), "the time NovaOS says");
        let ended = check("click", |_| Err(Error::Refused("no lease: …".into()))).unwrap().unwrap_err();
        assert!(ended.contains("back on your testing desktop") && ended.contains("not made"), "{ended}");
        assert_eq!(target(), Target::Automatic, "back on the testing desktop");
        assert_eq!(held(), None);
        set_target(before);
    }
}
