// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Dispatcher's permission mode from the phone (docs/phone/b2-manage.md §2): read in one Hub actor turn under the
//! release guard; a switch — admitted under the right to write, as a message — is checked against the mode in force (a stale
//! `from` is a `Conflict`), reserved in the ledger, checked again and made in ONE turn through `Hub::phone_mode` (the
//! window's `configure`: crossing «Без вопросов» starts the agent again), and accepted only once the store holds the
//! new mode. A repeat with the same message never switches twice.
use super::{consume::{failed, turn}, End, Owner};
use crate::phone::{owner::{admission::Admitted, delivery::Reservation, gate::Release}, serve::hub::persisted};
use nova_agent::Autonomy;
use nova_phone::{app::{Intent, Mode, Outcome, Payload, ResultBody}, ErrorCode};

/// The service's mode of a contract mode: the same five, by name.
pub(super) fn autonomy(mode: Mode) -> Autonomy {
    match mode {
        Mode::Ask => Autonomy::Ask, Mode::Auto => Autonomy::Auto, Mode::AcceptEdits => Autonomy::AcceptEdits, Mode::Plan => Autonomy::Plan,
        Mode::Reviewed => Autonomy::Reviewed,
    }
}

/// The contract's mode of a service mode.
pub(super) fn mode(autonomy: Autonomy) -> Mode {
    match autonomy {
        Autonomy::Ask => Mode::Ask, Autonomy::Auto => Mode::Auto, Autonomy::AcceptEdits => Mode::AcceptEdits, Autonomy::Plan => Mode::Plan,
        Autonomy::Reviewed => Mode::Reviewed,
    }
}

/// `Intent::Mode`: the mode in force and what the CLI offers; `Forbidden` for a session that is no Dispatcher of the project.
pub(super) fn read(owner: &Owner, admitted: &Admitted) -> Result<(Release, ResultBody), End> {
    let Intent::Mode { target } = &admitted.intent else { return Err(failed("not Mode")) };
    let (project, session) = (target.project.clone(), target.session);
    let (release, found) = turn(owner, admitted, move |hub| hub.phone_mode_of(&project, session))?;
    let body = match found {
        Some((now, offered)) => ResultBody::Mode { target: target.clone(), mode: mode(now), offered: offered.into_iter().map(mode).collect() },
        None => ResultBody::Error(ErrorCode::Forbidden),
    };
    Ok((release, body))
}

/// `Intent::SetMode`, as the module says.
pub(super) fn set(owner: &Owner, admitted: &Admitted) -> Result<(Release, Payload), End> {
    let Intent::SetMode { target, from, to, .. } = &admitted.intent else { return Err(failed("not SetMode")) };
    let binding = &admitted.registration.binding;
    let (from, to) = (autonomy(*from), autonomy(*to));
    let receipt = |release, outcome| -> Result<(Release, Payload), End> {
        Ok((release, Payload::Receipt { proof: admitted.proof, delivery: admitted.intent.delivery_digest(binding).map_err(failed)?, outcome }))
    };
    let refused = |release, code| Ok((release, Payload::Result { proof: admitted.proof, body: ResultBody::Error(code) }));
    // 1. The Dispatcher and its mode now (no effect yet).
    let (project, session) = (target.project.clone(), target.session);
    let (checked, found) = turn(owner, admitted, move |hub| hub.phone_mode_of(&project, session))?;
    // A repeat of a switch made answers from the ledger, though the mode is not `from` any more.
    if let Some(outcome) = owner.ledger.lock().map_err(failed)?.status(&admitted.intent, binding).map_err(failed)? { return receipt(checked, outcome); }
    let Some((now, offered)) = found else { return refused(checked, ErrorCode::Forbidden) };
    if !offered.contains(&to) { return refused(checked, ErrorCode::InvalidRequest); }
    if now != from { return receipt(checked, Outcome::Conflict); }
    // 2. Reserved durably before anything is switched.
    if let Reservation::Known(outcome) = owner.ledger.lock().map_err(failed)?.reserve(&admitted.intent, binding).map_err(failed)? {
        return receipt(checked, outcome);
    }
    // 3. Compared again and switched in one turn.
    let project = target.project.clone();
    let (release, switched) = turn(owner, admitted, move |hub| hub.phone_mode(&project, session, from, to))?;
    let outcome = match switched {
        Ok(()) => match persisted(&owner.hub, &owner.journals, session, move |m| !m.closed && m.info.autonomy == to) {
            Ok(true) => { owner.ledger.lock().map_err(failed)?.accept(&admitted.intent, binding).map_err(failed)?; Outcome::Accepted }
            other => { tracing::warn!(session, ?other, "phone: a mode switched, not seen stored"); Outcome::Uncertain }
        },
        // Changed, gone or refused between the check and the switch: nothing was switched.
        Err(why) => { tracing::info!(session, ?why, "phone: mode not switched"); Outcome::Conflict }
    };
    receipt(release, outcome)
}
