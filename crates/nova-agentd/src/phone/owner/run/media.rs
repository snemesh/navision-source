// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Media of profile 1 at the production owner (plan R7, docs/phone/b2-media.md): every operation first passes the
//! release guard in a Hub actor turn (registration, grant, project, session incarnation), then the owner's durable
//! staging store (`serve::media_store`) does its step. `SayWith` is one message: the staged blobs are copied by the
//! Hub's own file path (`files::store`), the delivery is reserved in the ledger, the Hub's Say with those files runs
//! as the gated effect, and `Accepted` comes only with the exact delivery identity durable in the journal — as text
//! Say. No policy of its own beyond the Hub's file limits; what a phone may open of the files an agent named is
//! `serve::links`'s (file links v1).
use super::{client_id, consume::{failed, turn}, End, Owner};
use crate::{phone::{owner::{admission::Admitted, delivery::Reservation, gate::Release}, serve::{capture, hub::durable,
    links, media_store::{Held, MediaStore, FILE_MAX, LIFETIME, STAGED_MAX}, placement, places, preview, session_files, site}}, server::Client};
use nova_agent::{follow::Delivery, wire::Message};
use nova_phone::app::{digest, media::{self as m, DeliveryStatus, Limits, MediaBody, MediaError, MediaIntent}, Binding, Id, Intent, Outcome, Payload,
    ResultBody, Target};
use std::{sync::mpsc, time::Instant};

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// The store's scope of a request: this device binding and exactly this session incarnation.
fn scope(binding: &Binding, target: &Target) -> Id {
    digest(&[b"NAVISION-CONNECT-MEDIA-SCOPE\0".as_slice(), &binding.computer, &binding.device, &binding.epoch, target.project.as_bytes(), b"\0",
        &target.session.to_be_bytes(), &target.incarnation].concat())
}

fn held(upload: Id, h: Held) -> MediaBody { MediaBody::Upload { upload, manifest: h.manifest, offset: h.offset, state: h.state } }
fn body(step: Result<MediaBody, MediaError>) -> MediaBody { step.unwrap_or_else(MediaBody::Refused) }
fn fresh() -> Id { use crate::phone::owner::ports::Fresh; super::Random.fresh() }

/// The phone's delivery identity of a message, as text Say carries it.
pub(super) fn delivery(binding: &Binding, message: &[u8; 16]) -> Delivery {
    Delivery { device_id: device_id(binding), client_msg_id: hex(message) }
}
/// The delivery `device_id` of this binding: which journal entries this phone sent (placement v1).
fn device_id(binding: &Binding) -> String { format!("phone:{}", hex(&digest(&[binding.computer, binding.device, binding.epoch].concat()))) }

pub(super) fn media(owner: &Owner, admitted: &Admitted, store: &MediaStore) -> Result<(Release, Payload), End> {
    let Intent::Media(mi) = &admitted.intent else { return Err(failed("not media")) };
    let proof = admitted.proof;
    if let MediaIntent::SayWith { .. } = mi { return say_with(owner, admitted, store); }
    // File links v1 asks the Hub, in the same turn, where the session works: the folders the policy opens files of.
    // Places v1 too: its folders and sites are the same session's.
    let folders = matches!(mi, MediaIntent::Links { .. } | MediaIntent::Open { .. } | MediaIntent::Places { .. } | MediaIntent::Listing { .. }
        | MediaIntent::OpenBelow { .. } | MediaIntent::Fetch { .. });
    let session = mi.target().session;
    let (release, place) = turn(owner, admitted, move |hub| if folders { hub.phone_folders(session) } else { None })?;
    let reach = place.and_then(|(cwd, project)| links::Reach::new(&cwd, &project, &nova_paths::xdg::agents_home()));
    // Wall-clock seconds: the store keeps them across restarts of the owner (its monotonic clock starts again at 0).
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(failed)?.as_secs();
    let (binding, target) = (&admitted.registration.binding, mi.target());
    let scope = scope(binding, target);
    let answer = match mi {
        MediaIntent::Limits { .. } => MediaBody::Limits(Limits { max_chunk: m::MAX_CHUNK as u32, max_blob: FILE_MAX, max_message: STAGED_MAX,
            lifetime: LIFETIME }),
        MediaIntent::Prepare { manifest, .. } => {
            let upload = m::upload_id(binding, target, manifest).map_err(failed)?;
            body(store.prepare(scope, upload, manifest, now).map(|h| held(upload, h)))
        }
        MediaIntent::Append { upload, offset, chunk, .. } => body(store.append(scope, *upload, *offset, chunk, now).map(|h| held(*upload, h))),
        MediaIntent::Finish { upload, .. } => body(store.finish(scope, *upload, fresh(), now).map(|h| held(*upload, h))),
        MediaIntent::Cancel { upload, .. } => body(store.cancel(scope, *upload, now).map(|h| held(*upload, h))),
        MediaIntent::Status { message, .. } => {
            let known = owner.ledger.lock().map_err(failed)?.by_message(message, binding).map_err(failed)?;
            MediaBody::Status { message: *message, status: match known {
                None => DeliveryStatus::Absent, Some(true) => DeliveryStatus::Accepted, Some(false) => DeliveryStatus::Unknown } }
        }
        MediaIntent::Files { .. } => {
            // Computer → phone: the session's own attachments and shots join the scope's capabilities first.
            body(session_files::listed(store, scope, &owner.journals, target.session).map(|files| MediaBody::Files { files }))
        }
        MediaIntent::Download { blob, offset, length, .. } => body(store.read(scope, *blob, *offset, *length).map(|(manifest, bytes)|
            MediaBody::Chunk { blob: *blob, size: manifest.size, sha256: manifest.sha256, offset: *offset, bytes })),
        MediaIntent::Placed { .. } => body(placement::placed(store, scope, &owner.journals, target.session, &device_id(binding))
            .map(|files| MediaBody::Placed { files })),
        MediaIntent::Preview { blob, edge, .. } =>
            body(preview::preview(store, scope, *blob, *edge).map(|picture| MediaBody::Preview { blob: *blob, picture })),
        // Capture v1: the compositor takes the picture on this connection's thread, never in the Hub's turn.
        MediaIntent::Sources { .. } => body(capture::sources(owner.desktop.as_ref()).map(|sources| MediaBody::Sources { sources })),
        MediaIntent::Capture { kind, id, .. } => body(capture::capture(store, scope, owner.desktop.as_ref(), *kind, *id, fresh())
            .map(|file| MediaBody::Captured { kind: *kind, id: *id, file })),
        // File links v1: the journal read and the file copied on this connection's thread, never in the Hub's turn.
        MediaIntent::Links { .. } => body(links::links(&owner.journals, target.session, reach.as_ref()).map(|links| MediaBody::Links { links })),
        MediaIntent::Open { entry, text, .. } => body(links::open(store, scope, &owner.journals, target.session, reach.as_ref(), (*entry, text), fresh())
            .map(|file| MediaBody::Opened { file })),
        // Places v1: the journal read, the folder listed and the site asked on this connection's thread, never in the
        // Hub's turn.
        MediaIntent::Places { .. } => body(places::places(&owner.journals, target.session, reach.as_ref()).map(|places| MediaBody::Places { places })),
        MediaIntent::Listing { entry, text, below, .. } => body(places::listing(&owner.journals, target.session, reach.as_ref(), (*entry, text), below)
            .map(|items| MediaBody::Listing { items })),
        MediaIntent::OpenBelow { entry, text, below, .. } =>
            body(places::open_below(places::Copy { store, scope, blob: fresh() }, &owner.journals, target.session, reach.as_ref(), (*entry, text), below)
                .map(|file| MediaBody::Opened { file })),
        MediaIntent::Fetch { entry, text, method, path, headers, body: sent, .. } => {
            let request = site::Request { method, path, headers, body: sent };
            body(site::fetch(places::Copy { store, scope, blob: fresh() }, &owner.journals, target.session, reach.as_ref(), (*entry, text), request)
                .map(|(status, headers, body)| MediaBody::Fetched { status, headers, body }))
        }
        MediaIntent::SayWith { .. } => return Err(failed("handled above")),
    };
    Ok((release, Payload::Result { proof, body: ResultBody::Media(answer) }))
}

/// Comment + capabilities as ONE message: copies made first (removed again unless the Hub took them), then the
/// reservation, then the Hub's Say with files as the gated effect, then durable admission.
fn say_with(owner: &Owner, admitted: &Admitted, store: &MediaStore) -> Result<(Release, Payload), End> {
    let Intent::Media(MediaIntent::SayWith { target, message, text, blobs }) = &admitted.intent else { return Err(failed("not SayWith")) };
    let (proof, binding) = (admitted.proof, &admitted.registration.binding);
    let (checked, ()) = turn(owner, admitted, |_| ())?;
    let refused = |e: MediaError| Ok((checked.clone(), Payload::Result { proof, body: ResultBody::Media(MediaBody::Refused(e)) }));
    let resolved = match store.resolve(scope(binding, target), blobs) { Ok(r) => r, Err(e) => return refused(e) };
    if resolved.iter().map(|(_, _, m)| m.size).sum::<u64>() > STAGED_MAX { return refused(MediaError::TooLarge); }
    let sources: Vec<String> = resolved.iter().map(|(_, p, _)| p.to_string_lossy().into_owned()).collect();
    let stored = match crate::files::store(&owner.journals.join(target.session.to_string()).join("files"), &sources) {
        Ok(stored) => stored, Err(_) => return refused(MediaError::Storage),
    };
    let reservation = match owner.ledger.lock().map_err(failed)?.reserve(&admitted.intent, binding) {
        Ok(r) => r, Err(e) => { crate::files::remove(&stored); return Err(failed(e)) }
    };
    let digest = admitted.intent.delivery_digest(binding).map_err(failed)?;
    let (release, outcome) = match reservation {
        Reservation::Known(outcome) => { crate::files::remove(&stored); (checked, outcome) }
        Reservation::New => {
            let delivery = delivery(binding, message);
            let mut sender = Client::new(client_id(), mpsc::sync_channel(1).0, None);
            sender.delivery = Some(delivery.clone());
            let (reply, rx) = mpsc::channel();
            let (project, session, text, files) = (target.project.clone(), target.session, text.clone(), stored.clone());
            let (release, ()) = match turn(owner, admitted, move |hub| hub.phone_files(&sender, &project, session, text, files, reply, Instant::now())) {
                Ok(r) => r, Err(e) => { crate::files::remove(&stored); return Err(e) }
            };
            let taken = !matches!(rx.recv(), Ok(Message::Error { .. }) | Err(_));
            if !taken { crate::files::remove(&stored); }
            let outcome = if taken && durable(&owner.hub, &owner.journals, target, &delivery).map_err(failed)? {
                owner.ledger.lock().map_err(failed)?.accept(&admitted.intent, binding).map_err(failed)?;
                let paths: Vec<_> = resolved.iter().zip(&stored).map(|((blob, ..), s)| (*blob, s.path.clone())).collect();
                store.delivered(&paths).map_err(failed)?;
                Outcome::Accepted
            } else { Outcome::Uncertain };
            (release, outcome)
        }
    };
    Ok((release, Payload::Receipt { proof, delivery: digest, outcome }))
}
