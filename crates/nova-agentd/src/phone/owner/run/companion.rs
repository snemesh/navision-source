// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's voice from the phone (docs/phone/b2-companion.md): the companion of the task the intent names, found or made
//! in ONE Hub actor turn under the release guard — which has checked the task's incarnation and project again — through
//! `Hub::phone_companion` (the desktop's `Request::Companion`, for a task of that project only), and named back as a
//! target with its incarnation, as `Targets` names a session: what `Talk` then takes. Making it twice gives the same one,
//! so the intent needs no message id and no ledger.
use super::{consume::{failed, turn}, End, Owner};
use crate::phone::owner::{admission::Admitted, gate::Release, guard::Incarnations};
use nova_phone::app::{Intent, ResultBody, Target};

/// `Intent::Companion`, as the module says; a refusal of the Hub is the owner's signed typed answer.
pub(super) fn companion(owner: &Owner, admitted: &Admitted) -> Result<(Release, ResultBody), End> {
    let Intent::Companion { target } = &admitted.intent else { return Err(failed("not Companion")) };
    let (project, of) = (target.project.clone(), target.session);
    let (release, made) = turn(owner, admitted, move |hub| hub.phone_companion(&project, of).map(|id| (id, hub.phone_created(id))))?;
    let body = match made {
        Ok((session, Some(created))) => {
            let incarnation = owner.incarnation.incarnation(session, created);
            ResultBody::Companion { of: target.clone(), companion: Target { project: target.project.clone(), session, incarnation } }
        }
        Ok((session, None)) => return Err(failed(format!("voice {session} has no creation stamp"))),
        Err(code) => ResultBody::Error(code),
    };
    Ok((release, body))
}
