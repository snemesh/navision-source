// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Data another program sends (a paste, a drop) on its way to the app:
//! read in a thread of its own, then decoded and handed over on the loop.

use super::Client;
use crate::{
    transfer::{self, read, PasteKind, Pasted},
    Event,
};
use smithay_client_toolkit::data_device_manager::{data_offer::DragOffer, ReadPipe};
use std::{io, os::fd::OwnedFd};

/// Who asked for the data.
pub(super) enum Target {
    /// [`crate::Cx::paste`]: text, as [`Event::Paste`].
    Text,
    /// [`crate::Cx::paste_any`]: [`crate::App::pasted`].
    Any,
    /// A drop at `pos`; the offer is finished once its data is in.
    Drop { pos: (f32, f32), offer: DragOffer },
}

/// What a reader thread read.
pub(super) struct Received {
    target: Target,
    kind: PasteKind,
    mime: String,
    got: io::Result<read::Got>,
}

impl Client {
    /// Read `pipe` (the `mime` of the offer) in a thread; [`Self::deliver`]
    /// gets the result.
    pub(super) fn receive(&mut self, pipe: ReadPipe, kind: PasteKind, mime: String, target: Target) {
        // The source writes once it hears of the request.
        let _ = self.conn.flush();
        let tx = self.received.clone();
        let (thread_mime, limit) = (mime.clone(), kind.limit());
        // The target goes with the thread and comes back with the data. If
        // no thread starts, a dropped offer goes with the next drag.
        let spawned = read::spawn(OwnedFd::from(pipe), limit, move |got| {
            let _ = tx.send(Received { target, kind, mime: thread_mime, got });
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, mime, "cannot read what was offered");
        }
    }

    /// The data is in: decode it and give it to whoever asked.
    pub(super) fn deliver(&mut self, r: Received) {
        let pasted = match r.got {
            Ok(got) => transfer::decode(r.kind, &r.mime, got.bytes, got.overflow),
            Err(err) => {
                tracing::warn!(%err, mime = r.mime, "cannot read what was offered");
                None
            }
        };
        match r.target {
            Target::Text => {
                if let Some(Pasted::Text(text)) = pasted {
                    self.event(Event::Paste(text));
                }
            }
            Target::Any => {
                if let Some(p) = pasted {
                    self.call(|app, cx| app.pasted(cx, p));
                }
            }
            Target::Drop { pos, offer } => {
                if pasted.is_some() {
                    super::dnd::finish(&offer);
                }
                offer.destroy();
                if let Some(p) = pasted {
                    self.call(|app, cx| app.dropped(cx, pos, p));
                }
            }
        }
    }
}
