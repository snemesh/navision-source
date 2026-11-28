// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed `Targets` read (revision 2, tag 17): the sessions of one granted project the device may address — the
//! project's dispatcher and its tasks — each with the incarnation every later target-bound intent must carry.
//! Proof consume, project scope and the projection are ONE Hub actor turn; nothing is paged or retained.
use super::*;
use super::gateway::Then;
use crate::server::Client;
use std::sync::Mutex;

/// Session id, dispatcher flag and the Hub's creation stamp, as the actor saw them in the proof's turn.
type Seen = Arc<Mutex<Option<Vec<(u64, bool, Option<i64>)>>>>;

impl Gateway {
    pub(super) fn targets(&self, client: &Client, proof: Signed, local: Id, intent: &Intent) -> io::Result<Payload> {
        let Intent::Targets { project } = intent else { return Err(error("not Targets")) };
        let proof_id = proof.digest().map_err(error)?;
        let seen: Seen = Arc::default(); let (out, asked) = (seen.clone(), project.clone());
        let then: Then = Box::new(move |hub, _| {
            let sessions = hub.phone_overview(std::slice::from_ref(&asked)).into_iter().flat_map(|p| p.sessions)
                .map(|s| (s.id, s.dispatcher, hub.phone_created(s.id))).collect();
            if let Ok(mut out) = out.lock() { *out = Some(sessions); }
        });
        self.authorize_guarded(client, intent, None, self.guard_then(proof, local, intent, true, Some(then)))?;
        let sessions = seen.lock().map_err(error)?.take().ok_or_else(|| error("Targets projection did not run"))?;
        // Only sessions whose incarnation this owner can later verify are named (the same stamp the proof guard checks).
        let mut targets: Vec<_> = sessions.into_iter().filter(|(id, _, created)| created.is_some() && self.created(*id) == *created)
            .map(|(id, dispatcher, _)| Addressed { target: self.target(id, project), dispatcher }).collect();
        targets.sort_by_key(|a| a.target.session);
        if targets.len() > 128 { return Err(error("Targets budget; no silent truncation")); }
        Ok(Payload::Result { proof: proof_id, body: ResultBody::Targets { project: project.clone(), targets } })
    }
}
