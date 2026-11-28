// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! D1 media operations on the owner: each one a signed proof checked in the Hub actor (grant, revoke, project
//! membership, session incarnation) before the store is touched; SayWith delivers through the EXISTING Hub path
//! for files (`files::store` into `<state>/<id>/files/`, then the user's Say with them), deduplicated by the same
//! global delivery ledger as text Say. Test executable only; no policy of its own beyond the Hub's file limits.
use super::*;
use super::gateway::Fault;
use crate::phone::serve::media_store::{FILE_MAX, LIFETIME, STAGED_MAX};
use crate::server::Client;
use nova_agent::{follow::Delivery, wire::Request};
use nova_phone::app::media::{self as m, DeliveryStatus, Limits, MediaBody, MediaError, MediaIntent};

/// The store's scope of a request: this device binding and exactly this session incarnation.
pub(super) fn scope(binding: &Binding, target: &Target) -> Id {
    let text = format!("D1-FIXTURE-MEDIA-SCOPE\0{}{}{}\0{}\0{}\0{}", keys::hex(&binding.computer), keys::hex(&binding.device),
        keys::hex(&binding.epoch), target.project, target.session, keys::hex(&target.incarnation));
    digest(text.as_bytes())
}
fn held(upload: Id, h: crate::phone::serve::media_store::Held) -> MediaBody {
    MediaBody::Upload { upload, manifest: h.manifest, offset: h.offset, state: h.state }
}
fn body(step: std::result::Result<MediaBody, MediaError>) -> MediaBody { step.unwrap_or_else(MediaBody::Refused) }

impl Gateway {
    fn now(&self) -> io::Result<u64> { Ok(self.state.lock().map_err(error)?.start.elapsed().as_secs()) }
    /// One authorized media intent → its signed payload. The proof is consumed in the actor before any store change.
    /// `fault` reaches only SayWith's boundaries; a lost ACK of any step is injected by `serve_any` after it.
    pub(super) fn media(&self, client: Client, proof: Signed, local: Id, intent: &Intent, fault: Fault) -> io::Result<Payload> {
        let Intent::Media(mi) = intent else { return Err(error("not media")) };
        let proof_id = proof.digest().map_err(error)?;
        if let MediaIntent::SayWith { .. } = mi { return self.say_with(client, proof, local, intent, fault); }
        self.authorize_message(&client, proof, local, intent, None, true)?;
        let (target, now) = (mi.target(), self.now()?); let scope = scope(&self.binding, target);
        let answer = match mi {
            MediaIntent::Limits { .. } => MediaBody::Limits(Limits { max_chunk: m::MAX_CHUNK as u32, max_blob: FILE_MAX, max_message: STAGED_MAX,
                lifetime: LIFETIME }),
            MediaIntent::Prepare { manifest, .. } => {
                let upload = m::upload_id(&self.binding, target, manifest).map_err(error)?;
                body(self.media.prepare(scope, upload, manifest, now).map(|h| held(upload, h)))
            }
            MediaIntent::Append { upload, offset, chunk, .. } => body(self.media.append(scope, *upload, *offset, chunk, now).map(|h| held(*upload, h))),
            MediaIntent::Finish { upload, .. } => body(self.media.finish(scope, *upload, fresh(), now).map(|h| held(*upload, h))),
            MediaIntent::Cancel { upload, .. } => body(self.media.cancel(scope, *upload, now).map(|h| held(*upload, h))),
            MediaIntent::Status { message, .. } => MediaBody::Status { message: *message, status: match self.ledger.status(*message, &self.binding)? {
                None => DeliveryStatus::Absent, Some(true) => DeliveryStatus::Accepted, Some(false) => DeliveryStatus::Unknown } },
            MediaIntent::Files { .. } => body(self.media.files(scope).map(|files| MediaBody::Files { files })),
            MediaIntent::Download { blob, offset, length, .. } => body(self.media.read(scope, *blob, *offset, *length).map(|(manifest, bytes)|
                MediaBody::Chunk { blob: *blob, size: manifest.size, sha256: manifest.sha256, offset: *offset, bytes })),
            // The fixture keeps no session journal of its own to place files in: placement v1 is the production owner's.
            MediaIntent::Placed { .. } => MediaBody::Refused(MediaError::NotFound),
            MediaIntent::Preview { blob, edge, .. } => body(crate::phone::serve::preview::preview(&self.media, scope, *blob, *edge)
                .map(|picture| MediaBody::Preview { blob: *blob, picture })),
            // The fixture has no desktop: capture v1 is the production owner's.
            MediaIntent::Sources { .. } | MediaIntent::Capture { .. } => MediaBody::Refused(MediaError::Unavailable),
            // Nor a session journal whose words name files: file links v1 is the production owner's.
            MediaIntent::Links { .. } => MediaBody::Links { links: Vec::new() },
            MediaIntent::Open { .. } => MediaBody::Refused(MediaError::NotFound),
            // Nor folders or sites: places v1 is the production owner's.
            MediaIntent::Places { .. } => MediaBody::Places { places: Vec::new() },
            MediaIntent::Listing { .. } | MediaIntent::OpenBelow { .. } | MediaIntent::Fetch { .. } => MediaBody::Refused(MediaError::NotFound),
            MediaIntent::SayWith { .. } => unreachable!("handled above"),
        };
        Ok(Payload::Result { proof: proof_id, body: ResultBody::Media(answer) })
    }

    /// Comment + capabilities as ONE message: copies made first (a refused or known message removes them), then
    /// the global reservation, then the Hub's own Say with files; Accepted only with the exact delivery identity
    /// durable in the journal, as for text Say.
    fn say_with(&self, mut client: Client, proof: Signed, local: Id, intent: &Intent, fault: Fault) -> io::Result<Payload> {
        let Intent::Media(MediaIntent::SayWith { target, message, text, blobs }) = intent else { return Err(error("not SayWith")) };
        let proof_id = proof.digest().map_err(error)?;
        self.authorize_message(&client, proof.clone(), local, intent, None, false)?;
        let refused = |e: MediaError| -> io::Result<Payload> {
            self.authorize_message(&client, proof.clone(), local, intent, None, true)?;
            Ok(Payload::Result { proof: proof_id, body: ResultBody::Media(MediaBody::Refused(e)) })
        };
        let resolved = match self.media.resolve(scope(&self.binding, target), blobs) { Ok(r) => r, Err(e) => return refused(e) };
        if resolved.iter().map(|(_, _, m)| m.size).sum::<u64>() > STAGED_MAX { return refused(MediaError::TooLarge); }
        let sources: Vec<String> = resolved.iter().map(|(_, p, _)| p.to_string_lossy().into_owned()).collect();
        let stored = match crate::files::store(&self.dir.join(target.session.to_string()).join("files"), &sources) {
            Ok(stored) => stored, Err(_) => return refused(MediaError::Storage),
        };
        let reservation = match self.ledger.reserve(intent, &self.binding) { Ok(r) => r, Err(e) => { crate::files::remove(&stored); return Err(e) } };
        let delivery = Delivery { device_id: format!("d1-fixture:{}", keys::hex(&digest(&[self.binding.computer, self.binding.device,
            self.binding.epoch].concat()))), client_msg_id: keys::hex(message) };
        client.delivery = Some(delivery.clone());
        let outcome = match reservation {
            super::ledger::Reservation::Known(outcome) => {
                crate::files::remove(&stored); self.authorize_message(&client, proof, local, intent, None, true)?; outcome
            }
            super::ledger::Reservation::New if fault == Fault::AfterIntent => {
                crate::files::remove(&stored); self.authorize_message(&client, proof, local, intent, None, true)?; Outcome::Uncertain
            }
            super::ledger::Reservation::New => {
                let request = Request::Say { id: target.session, text: text.clone(), attachments: vec![], follow: Default::default(),
                    aside: None, reaction: None, heard: false };
                let paths: Vec<_> = resolved.iter().zip(&stored).map(|((blob, ..), s)| (*blob, s.path.clone())).collect();
                let guard = self.guard(proof, local, intent, true);
                if let Err(e) = self.authorize_files(&client, intent, request, stored.clone(), guard) { crate::files::remove(&stored); return Err(e); }
                if fault != Fault::AfterHub && self.durable_admitted(intent, &delivery)? {
                    self.ledger.accept(intent, &self.binding)?; self.media.delivered(&paths)?; Outcome::Accepted
                } else { Outcome::Uncertain }
            }
        };
        Ok(Payload::Receipt { proof: proof_id, delivery: intent.delivery_digest(&self.binding).map_err(error)?, outcome })
    }
}
