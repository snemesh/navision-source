// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pixels the scene names by hash (app icons, covers), kept for the client
//! to ask for. The compositor sends each bitmap once per connection; a
//! client asks for what it has not cached. Bounded by bytes: the oldest
//! asked-for go first, but never one a window's current list shows
//! ([`Blobs::pin`]: the programs' scenes, `apps`).

use nova_remote_protocol::blob::{Blob, BlobId};
use nova_remote_protocol::hello::Takes;
use nova_remote_protocol::surface::BATCH_BYTES;
use nova_remote_protocol::wire::MAX_FRAME;
use std::collections::{HashMap, VecDeque};

/// Bytes of bitmaps kept. Why: every bitmap the screens show now must be
/// here when a client (new, or with an emptied cache) asks for it. The
/// shell shows a few hundred icons at most (Dock, launcher, menus) at up to
/// 256x256x4 = 256 KiB each at scale 2, about 100 MiB in the worst case;
/// twice that leaves room for covers and what changed recently. What it
/// cuts: a bitmap not asked for since 256 MiB of newer ones arrived; the
/// client then gets `Missing` and draws the scene without it until the
/// compositor names it again on its next connection.
const BUDGET: usize = 256 << 20;

pub struct Blobs {
    bytes: HashMap<BlobId, Vec<u8>>,
    /// Oldest first; an id appears once.
    order: VecDeque<BlobId>,
    size: usize,
    budget: usize,
    /// How many windows pin each id; one not here may go.
    pins: HashMap<BlobId, u32>,
}

impl Default for Blobs {
    fn default() -> Self {
        Self::with_budget(BUDGET)
    }
}

impl Blobs {
    /// A store of `budget` bytes instead of [`BUDGET`] (the tests' small one).
    pub fn with_budget(budget: usize) -> Self {
        Self { bytes: HashMap::new(), order: VecDeque::new(), size: 0, budget, pins: HashMap::new() }
    }

    /// Keep `bytes` of `id`, the newest. Past the budget the oldest that no
    /// window pins go, never the one just put; with every other one
    /// pinned the store stays over its budget until a pin goes.
    pub fn put(&mut self, id: BlobId, bytes: Vec<u8>) {
        if self.bytes.contains_key(&id) {
            self.touch(id);
            return;
        }
        self.size += bytes.len();
        self.bytes.insert(id, bytes);
        self.order.push_back(id);
        while self.size > self.budget {
            let older = self.order.len() - 1;
            let Some(i) = self.order.iter().take(older).position(|o| !self.pins.contains_key(o)) else { break };
            let Some(old) = self.order.remove(i) else { break };
            if let Some(gone) = self.bytes.remove(&old) {
                self.size -= gone.len();
            }
        }
    }

    /// Bytes of bitmaps one program's scene may pin: those its list shows
    /// and those sent since its last frame. Why: what is pinned never gives
    /// way, so a program that sends pictures without end would hold the
    /// whole store; half the budget is a 4K screenshot (33 MB) three times
    /// over. What it cuts: a scene that holds more goes as pixels.
    pub fn window_share(&self) -> usize {
        self.budget / 2
    }

    /// Bytes of bitmaps every program's scene together may pin. Why: the
    /// other half is the shell's icons and covers (about 100 MiB at worst,
    /// see [`BUDGET`]), which the compositor sends once a connection and a
    /// client asks for again after it reconnects. What it cuts: the scene
    /// whose bitmap would cross it goes as pixels; the others keep theirs.
    pub fn apps_share(&self) -> usize {
        self.budget / 2
    }

    /// Whether `id` is kept, without making it the newest (as [`Blobs::get`] does).
    pub fn has(&self, id: &BlobId) -> bool {
        self.bytes.contains_key(id)
    }

    /// A window shows `id` (or will with its next frame): it does not go
    /// until every window that pinned it [`Blobs::unpin`]s it. It may be
    /// pinned before it is put.
    pub fn pin(&mut self, id: BlobId) {
        *self.pins.entry(id).or_default() += 1;
    }

    /// One window no longer shows `id`.
    pub fn unpin(&mut self, id: &BlobId) {
        if let Some(n) = self.pins.get_mut(id) {
            *n -= 1;
            if *n == 0 {
                self.pins.remove(id);
            }
        }
    }

    pub fn get(&mut self, id: &BlobId) -> Option<Vec<u8>> {
        let bytes = self.bytes.get(id).cloned()?;
        self.touch(*id);
        Some(bytes)
    }

    fn touch(&mut self, id: BlobId) {
        if let Some(i) = self.order.iter().position(|o| *o == id) {
            self.order.remove(i);
            self.order.push_back(id);
        }
    }
}

/// The messages that bring `bytes` of `id` to a client that takes `takes`.
/// One `Blob::Bytes` when it is at most `BATCH_BYTES` (to every client), or
/// when the client does not join parts and it fits a message; to a client
/// with `takes.parts`, `Blob::Part`s of at most `BATCH_BYTES` each, in
/// order, each packed with zstd as a frame of its own when the client
/// `takes.packed`; `Missing` with a warning when it is too big for a
/// message and the client does not join parts.
pub fn messages(takes: Takes, id: BlobId, bytes: Vec<u8>) -> Vec<Blob> {
    if bytes.len() <= BATCH_BYTES {
        return vec![Blob::Bytes { id, bytes }];
    }
    if takes.parts {
        let of = bytes.len().div_ceil(BATCH_BYTES) as u32;
        let parts: std::io::Result<Vec<Blob>> = bytes
            .chunks(BATCH_BYTES)
            .zip(0..)
            .map(|(chunk, part)| {
                let bytes = if takes.packed { zstd::bulk::compress(chunk, crate::pack::LEVEL)? } else { chunk.to_vec() };
                Ok(Blob::Part { hash: id, part, of, bytes })
            })
            .collect();
        return parts.unwrap_or_else(|err| {
            tracing::warn!(?id, len = bytes.len(), %err, "remote: a picture's parts did not pack; the client draws without it");
            vec![Blob::Missing(id)]
        });
    }
    if bytes.len() + ENVELOPE <= MAX_FRAME {
        return vec![Blob::Bytes { id, bytes }];
    }
    tracing::warn!(?id, len = bytes.len(), limit = MAX_FRAME, "remote: a picture too big for a message to a client that joins no parts; it draws without it");
    vec![Blob::Missing(id)]
}

/// What `Blob::Bytes` adds around its pixels on the wire, with room to
/// spare: its kind, the hash, the lengths (CBOR, under a hundred bytes).
const ENVELOPE: usize = 1 << 10;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_oldest_goes_past_the_budget() {
        let mut blobs = Blobs::default();
        let big = |b: u8| vec![b; BUDGET / 2];
        let (a, b, c) = (BlobId::of(&[1]), BlobId::of(&[2]), BlobId::of(&[3]));
        blobs.put(a, big(1));
        blobs.put(b, big(2));
        assert!(blobs.get(&a).is_some(), "a is now the newest");
        blobs.put(c, big(3));
        assert!(blobs.get(&b).is_none(), "b was the oldest");
        assert!(blobs.get(&a).is_some() && blobs.get(&c).is_some());
    }

    // ---- T25 ----
    //
    // A picture over `BATCH_BYTES` goes to a client that joins parts
    // (`takes.parts`) as `Blob::Part`s, each of at most `BATCH_BYTES`,
    // packed with zstd when it `takes.packed`; to an older client as
    // before: whole when it fits a message, `Missing` when it does not
    // (sent whole, it would end the stream).

    use nova_remote_protocol::surface::BATCH_BYTES;
    use nova_remote_protocol::wire::{self, MAX_FRAME};
    use std::sync::{Arc, Mutex};
    use tracing::Level;

    /// A 4K screenshot: 3840×2160 at 4 bytes, 33 MB, its rows alike.
    fn shot() -> Vec<u8> {
        (0..3840 * 2160 * 4).map(|i: usize| (i / 4096 % 251) as u8).collect()
    }

    const NEW: Takes = Takes { packed: true, parts: true };

    /// A message as a line: what it is and how many bytes, not the bytes.
    pub(crate) fn brief(blob: &Blob) -> String {
        match blob {
            Blob::Bytes { id, bytes } => format!("Bytes({id:?}, {} bytes)", bytes.len()),
            Blob::Missing(id) => format!("Missing({id:?})"),
            Blob::Part { hash, part, of, bytes } => format!("Part({hash:?}, {part} of {of}, {} bytes)", bytes.len()),
        }
    }

    fn briefs(sent: &[Blob]) -> Vec<String> {
        sent.iter().map(brief).collect()
    }

    /// The parts of `id`, in order: their bytes as they came.
    fn parts(id: BlobId, sent: &[Blob]) -> Vec<Vec<u8>> {
        let of = sent.len() as u32;
        sent.iter()
            .zip(0..)
            .map(|(blob, n)| match blob {
                Blob::Part { hash, part, of: count, bytes } => {
                    assert_eq!((*hash, *part, *count), (id, n, of), "part {n} of {of}, named by the hash of the whole");
                    let framed = wire::frame(blob).map(|f| f.len());
                    assert!(framed.as_ref().is_ok_and(|&len| len <= MAX_FRAME), "part {n} goes in one message: {framed:?}");
                    bytes.clone()
                }
                other => panic!("message {n} of a picture in parts: {}", brief(other)),
            })
            .collect()
    }

    #[test]
    fn blob_over_16mib_splits() {
        let whole = shot();
        let id = BlobId::of(&whole);
        let sent = messages(NEW, id, whole.clone());
        assert!(sent.len() > 1, "33 MB in one message: {} messages", sent.len());
        let parts = parts(id, &sent);
        let mut joined = Vec::new();
        for (n, part) in parts.iter().enumerate() {
            let chunk = zstd::bulk::decompress(part, BATCH_BYTES).unwrap_or_else(|e| panic!("part {n} is one zstd frame of at most BATCH_BYTES: {e}"));
            joined.extend(chunk);
        }
        assert!(joined == whole, "the parts joined are the picture: {} bytes of {}", joined.len(), whole.len());
        let packed: usize = parts.iter().map(Vec::len).sum();
        assert!(packed * 4 < whole.len(), "packed: {packed} bytes for {}", whole.len());
    }

    #[test]
    fn a_picture_over_batch_bytes_goes_in_parts_to_a_client_that_joins_them() {
        // Under a message's limit, yet over a batch: parts too, so that one
        // picture does not hold the stream longer than a batch.
        let whole: Vec<u8> = (0..BATCH_BYTES * 2 + 5).map(|i| (i % 253) as u8).collect();
        let id = BlobId::of(&whole);
        let sent = messages(NEW, id, whole.clone());
        let joined: Vec<u8> = parts(id, &sent).iter().flat_map(|p| zstd::bulk::decompress(p, BATCH_BYTES).unwrap()).collect();
        assert!(sent.len() >= 3 && joined == whole, "{} parts", sent.len());
    }

    #[test]
    fn parts_are_not_packed_for_a_client_that_does_not_take_packed() {
        let whole = shot();
        let id = BlobId::of(&whole);
        let sent = messages(Takes { packed: false, parts: true }, id, whole.clone());
        let parts = parts(id, &sent);
        assert!(parts.iter().all(|p| p.len() <= BATCH_BYTES), "each part at most BATCH_BYTES: {:?}", parts.iter().map(Vec::len).collect::<Vec<_>>());
        assert!(parts.concat() == whole, "the parts as they are, joined, are the picture");
    }

    #[test]
    fn a_small_picture_goes_whole_to_every_client() {
        // Guard: `Blob::Bytes` is the pixels as they are, whatever the client takes.
        let small = vec![7; BATCH_BYTES];
        let id = BlobId::of(&small);
        let whole = [Blob::Bytes { id, bytes: small.clone() }];
        for takes in [Takes::default(), NEW, Takes { packed: true, parts: false }, Takes { packed: false, parts: true }] {
            let sent = messages(takes, id, small.clone());
            assert_eq!(briefs(&sent), briefs(&whole), "{takes:?}");
            assert!(sent == whole, "{takes:?}: the pixels as they are");
        }
    }

    #[test]
    fn an_older_client_gets_a_big_picture_whole_as_before() {
        // Guard: it fits a message, and the client does not join parts.
        let big = vec![9; BATCH_BYTES * 3];
        let id = BlobId::of(&big);
        let whole = [Blob::Bytes { id, bytes: big.clone() }];
        for takes in [Takes::default(), Takes { packed: true, parts: false }] {
            let sent = messages(takes, id, big.clone());
            assert_eq!(briefs(&sent), briefs(&whole), "{takes:?}");
            assert!(sent == whole, "{takes:?}: the pixels as they are");
        }
    }

    #[test]
    fn an_older_client_gets_missing_for_a_picture_over_a_message_and_it_is_logged() {
        let whole = shot();
        let id = BlobId::of(&whole);
        let (sent, lines) = logged(|| messages(Takes::default(), id, whole));
        assert_eq!(briefs(&sent), [brief(&Blob::Missing(id))], "33 MB whole would end the stream: the client draws without it");
        let warned: Vec<_> = lines.iter().filter(|(l, _)| *l == Level::WARN).collect();
        assert_eq!(warned.len(), 1, "one warning for it: {lines:#?}");
    }

    #[test]
    fn the_store_keeps_a_4k_picture() {
        // Guard: 33 MB is under the budget.
        let mut blobs = Blobs::default();
        let whole = shot();
        let id = BlobId::of(&whole);
        blobs.put(id, whole.clone());
        assert!(blobs.get(&id).is_some_and(|b| b == whole));
    }

    // ---- T36c ----

    /// Guard: what the programs' scenes may pin, of the default budget and
    /// of a test's small one alike. A window at most half the budget; every
    /// window together at most the budget, and less: the shell's icons and
    /// covers (about 100 MiB at worst, see `BUDGET`), which the compositor
    /// sends once a connection, keep their room.
    #[test]
    fn the_shares_leave_the_shell_its_pictures() {
        for blobs in [Blobs::default(), Blobs::with_budget(16 << 10), Blobs::with_budget(3 << 20)] {
            let (window, apps, budget) = (blobs.window_share(), blobs.apps_share(), blobs.budget);
            assert!(window > 0 && window <= budget / 2, "a window: {window} of {budget}");
            assert!(window <= apps, "a window within every window together: {window}, {apps}");
            assert!(apps < budget, "every window together: {apps} of {budget}, the shell keeps some");
            assert!((budget - apps) * 3 >= budget, "the shell keeps at least a third: {} of {budget}", budget - apps);
        }
        let blobs = Blobs::default();
        assert!(BUDGET - blobs.apps_share() >= 100 << 20, "the shell's 100 MiB of icons at worst: {}", BUDGET - blobs.apps_share());
    }

    // ---- logs ----

    /// Every event logged while it is the subscriber: its level and fields.
    struct Catch(Arc<Mutex<Vec<(Level, String)>>>);

    struct Text(String);

    impl tracing::field::Visit for Text {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{}={:?} ", field.name(), value));
        }
    }

    impl tracing::Subscriber for Catch {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The process-wide subscriber: drops everything, but answers every
    /// callsite "sometimes" (see surfaces.rs: otherwise a line first
    /// reached by a test without `Catch` is cached as "never").
    struct Quiet;

    impl tracing::Subscriber for Quiet {
        fn register_callsite(&self, _: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            false
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    static QUIET: std::sync::Once = std::sync::Once::new();

    pub(crate) fn logged<T>(run: impl FnOnce() -> T) -> (T, Vec<(Level, String)>) {
        QUIET.call_once(|| {
            let _ = tracing::subscriber::set_global_default(Quiet);
        });
        let lines = Arc::new(Mutex::new(Vec::new()));
        let out = tracing::subscriber::with_default(Catch(lines.clone()), run);
        let lines = lines.lock().unwrap().clone();
        (out, lines)
    }
}
