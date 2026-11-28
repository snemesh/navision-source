// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pictures the server's scenes show (app icons, a song's cover, tray
//! icons), by the hash of their pixels: each arrives once, is checked
//! against its hash and stays one [`Bitmap`], so the renderer keeps one
//! texture for it however many frames show it. Bounded: what no frame has
//! shown for longest goes first, and comes back by hash if shown again.

use nova_paint::Bitmap;
use nova_remote_protocol::scene::BitmapRef;
use nova_remote_protocol::surface::SurfaceId;
use nova_remote_protocol::BlobId;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Bytes of pixels kept. A dock icon is ~64 KiB at scale 2, a cover ~1 MiB,
/// a desktop shows a few hundred pictures at most: this holds every picture
/// of a busy desktop several times over, and is small beside the GPU's
/// copies of them.
pub const BUDGET: usize = 96 << 20;

struct Kept {
    bitmap: Bitmap,
    /// The frame that last showed it.
    seen: u64,
}

pub struct Bitmaps {
    kept: HashMap<BlobId, Kept>,
    bytes: usize,
    budget: usize,
    frame: u64,
    /// Asked of the server and not here yet: what size they must be.
    asked: HashMap<BlobId, (u32, u32)>,
    /// Shown by a frame and not asked for yet.
    wanted: HashSet<BlobId>,
    /// Parts come so far of asked pictures too big for one message.
    joining: HashMap<BlobId, Join>,
    /// The pictures of app windows' current lists, by window: kept over
    /// the budget ([`Bitmaps::pin`]).
    pins: HashMap<SurfaceId, Vec<BlobId>>,
}

/// The parts of one picture so far, by number (no room made for a count
/// the server names: it may be anything).
struct Join {
    of: u32,
    parts: BTreeMap<u32, Vec<u8>>,
    bytes: usize,
}

/// Pixels that are not what their hash or their size says.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("the pixels do not hash to {0:?}")]
    Hash(BlobId),
    #[error("{got} bytes are not a {width}×{height} picture")]
    Size { width: u32, height: u32, got: usize },
    #[error("nobody asked for {0:?}")]
    Unasked(BlobId),
    #[error("part {part} of {of} of {id:?} does not fit the parts before it")]
    Part { id: BlobId, part: u32, of: u32 },
}

impl Default for Bitmaps {
    fn default() -> Self {
        Self::with_budget(BUDGET)
    }
}

impl Bitmaps {
    pub fn with_budget(budget: usize) -> Self {
        Self {
            kept: HashMap::new(),
            bytes: 0,
            budget,
            frame: 0,
            asked: HashMap::new(),
            wanted: HashSet::new(),
            joining: HashMap::new(),
            pins: HashMap::new(),
        }
    }

    /// A new frame is being made: what it shows counts as seen now.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// The bitmap a scene names, if it is here; if not, it is wanted.
    pub fn get(&mut self, r: &BitmapRef) -> Option<Bitmap> {
        if let Some(kept) = self.kept.get_mut(&r.blob) {
            kept.seen = self.frame;
            return Some(kept.bitmap.clone());
        }
        if !self.asked.contains_key(&r.blob) {
            self.wanted.insert(r.blob);
            self.asked.insert(r.blob, (r.width, r.height));
        }
        None
    }

    /// What to ask the server for now: each picture once.
    pub fn wants(&mut self) -> Vec<BlobId> {
        let mut wants: Vec<BlobId> = self.wanted.drain().collect();
        wants.sort();
        wants
    }

    /// Pixels came for `id`.
    pub fn arrived(&mut self, id: BlobId, rgba: Vec<u8>) -> Result<(), Refused> {
        let &(width, height) = self.asked.get(&id).ok_or(Refused::Unasked(id))?;
        if Some(rgba.len()) != rgba_len(width, height) {
            self.asked.remove(&id);
            return Err(Refused::Size { width, height, got: rgba.len() });
        }
        if !id.matches(&rgba) {
            self.asked.remove(&id);
            return Err(Refused::Hash(id));
        }
        self.asked.remove(&id);
        self.bytes += rgba.len();
        self.kept.insert(id, Kept { bitmap: Bitmap::new(width, height, rgba), seen: self.frame });
        self.trim();
        Ok(())
    }

    /// Part `part` of `of` of the pixels of `id`, a picture too big for
    /// one message (`Blob::Part`, unpacked by the connection). Parts may
    /// come in any order; once all `of` are here they are joined in their
    /// order and taken as [`Bitmaps::arrived`] takes pixels (size, hash).
    /// Refused, and asked again if a frame shows it: a part of a picture
    /// not asked for, `part` not below `of`, an `of` other than the first
    /// part's, a part that came already, more bytes than the asked size.
    pub fn part(&mut self, id: BlobId, part: u32, of: u32, bytes: Vec<u8>) -> Result<(), Refused> {
        let &(width, height) = self.asked.get(&id).ok_or(Refused::Unasked(id))?;
        let join = self.joining.entry(id).or_insert_with(|| Join { of, parts: BTreeMap::new(), bytes: 0 });
        let refused = if part >= of || join.of != of || join.parts.contains_key(&part) {
            Some(Refused::Part { id, part, of })
        } else if rgba_len(width, height).is_none_or(|len| join.bytes + bytes.len() > len) {
            Some(Refused::Size { width, height, got: join.bytes + bytes.len() })
        } else {
            None
        };
        if let Some(refused) = refused {
            self.missing(id);
            return Err(refused);
        }
        join.bytes += bytes.len();
        join.parts.insert(part, bytes);
        if join.parts.len() < of as usize {
            return Ok(());
        }
        let Some(join) = self.joining.remove(&id) else { return Ok(()) };
        let mut rgba = Vec::with_capacity(join.bytes);
        for bytes in join.parts.into_values() {
            rgba.extend_from_slice(&bytes);
        }
        self.arrived(id, rgba)
    }

    /// The pictures app window `window`'s current list shows, in place of
    /// those it showed before: kept whatever the frames of the screen show
    /// and however long the window is not drawn again (it is drawn only
    /// when it changes), and counted in the one budget with the rest.
    pub fn pin(&mut self, window: SurfaceId, shows: &[BlobId]) {
        self.pins.insert(window, shows.to_vec());
    }

    /// App window `window` is gone: its pictures are kept no longer than any other.
    pub fn unpin(&mut self, window: SurfaceId) {
        self.pins.remove(&window);
    }

    /// The server no longer has it: it is asked again if a frame shows it.
    pub fn missing(&mut self, id: BlobId) {
        self.asked.remove(&id);
        self.joining.remove(&id);
    }

    /// A new connection: what was asked of the old one will not come.
    pub fn reconnected(&mut self) {
        self.asked.clear();
        self.wanted.clear();
        self.joining.clear();
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    fn trim(&mut self) {
        let pinned: HashSet<BlobId> = self.pins.values().flatten().copied().collect();
        while self.bytes > self.budget {
            // Never what the frame being made shows, nor an app window's list.
            let Some((&id, _)) = self.kept.iter().filter(|(id, k)| k.seen < self.frame && !pinned.contains(id)).min_by_key(|(_, k)| k.seen) else {
                return;
            };
            if let Some(gone) = self.kept.remove(&id) {
                self.bytes -= gone.bitmap.rgba.len();
            }
        }
    }
}

/// The bytes of a `width` × `height` RGBA picture; `None` when that is
/// more than memory can hold. The sizes come from the wire: a product
/// that overflows must not wrap to a small one.
pub(crate) fn rgba_len(width: u32, height: u32) -> Option<usize> {
    (width as usize).checked_mul(height as usize)?.checked_mul(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(seed: u8, w: u32, h: u32) -> (BitmapRef, Vec<u8>) {
        let rgba = vec![seed; (w * h * 4) as usize];
        (BitmapRef { width: w, height: h, blob: BlobId::of(&rgba) }, rgba)
    }

    #[test]
    fn a_picture_is_asked_once_and_kept_as_one_bitmap() {
        let mut bitmaps = Bitmaps::default();
        let (r, rgba) = picture(1, 2, 2);
        assert_eq!(bitmaps.get(&r), None);
        assert_eq!(bitmaps.get(&r), None);
        assert_eq!(bitmaps.wants(), [r.blob]);
        assert!(bitmaps.wants().is_empty(), "asked once");
        bitmaps.arrived(r.blob, rgba).unwrap();
        let a = bitmaps.get(&r).unwrap();
        let b = bitmaps.get(&r).unwrap();
        assert_eq!(a.id(), b.id(), "one texture for it");
        assert!(bitmaps.wants().is_empty());
    }

    #[test]
    fn wrong_pixels_are_refused_and_asked_again() {
        let mut bitmaps = Bitmaps::default();
        let (r, _) = picture(1, 2, 2);
        let (_, other) = picture(2, 2, 2);
        bitmaps.get(&r);
        bitmaps.wants();
        assert_eq!(bitmaps.arrived(r.blob, other), Err(Refused::Hash(r.blob)));
        assert_eq!(bitmaps.arrived(r.blob, vec![0; 3]), Err(Refused::Unasked(r.blob)), "no longer asked");
        bitmaps.get(&r);
        assert_eq!(bitmaps.wants(), [r.blob]);
        assert!(matches!(bitmaps.arrived(r.blob, vec![1; 3]), Err(Refused::Size { got: 3, .. })));
        let (stranger, rgba) = picture(9, 1, 1);
        assert_eq!(bitmaps.arrived(stranger.blob, rgba), Err(Refused::Unasked(stranger.blob)));
    }

    #[test]
    fn the_longest_unseen_picture_goes_first_but_never_one_on_screen() {
        let mut bitmaps = Bitmaps::with_budget(2 * 16);
        let pictures: Vec<_> = (1..=3).map(|i| picture(i, 2, 2)).collect();
        for (r, rgba) in &pictures {
            bitmaps.begin_frame();
            bitmaps.get(r);
            bitmaps.arrived(r.blob, rgba.clone()).unwrap();
        }
        assert_eq!(bitmaps.bytes(), 32);
        bitmaps.begin_frame();
        assert!(bitmaps.get(&pictures[0].0).is_none(), "the first went");
        assert!(bitmaps.get(&pictures[1].0).is_some());
        assert!(bitmaps.get(&pictures[2].0).is_some());

        let mut tight = Bitmaps::with_budget(16);
        tight.begin_frame();
        for (r, rgba) in &pictures[..2] {
            tight.get(r);
            tight.arrived(r.blob, rgba.clone()).unwrap();
        }
        assert!(tight.get(&pictures[0].0).is_some() && tight.get(&pictures[1].0).is_some(), "both are on screen");
    }

    #[test]
    fn after_a_reconnect_what_was_asked_is_asked_again() {
        let mut bitmaps = Bitmaps::default();
        let (r, _) = picture(1, 1, 1);
        bitmaps.get(&r);
        bitmaps.wants();
        bitmaps.reconnected();
        bitmaps.get(&r);
        assert_eq!(bitmaps.wants(), [r.blob]);
        bitmaps.missing(r.blob);
        bitmaps.get(&r);
        assert_eq!(bitmaps.wants(), [r.blob]);
    }

    // ---- T25: a picture too big for one message comes in parts ----

    /// A picture whose bytes say where they are, cut into `n` parts.
    fn cut(w: u32, h: u32, n: usize) -> (BitmapRef, Vec<u8>, Vec<Vec<u8>>) {
        let rgba: Vec<u8> = (0..(w * h * 4) as usize).map(|i| (i % 251) as u8).collect();
        let r = BitmapRef { width: w, height: h, blob: BlobId::of(&rgba) };
        let parts = rgba.chunks(rgba.len().div_ceil(n)).map(<[u8]>::to_vec).collect();
        (r, rgba, parts)
    }

    fn asked(bitmaps: &mut Bitmaps, r: &BitmapRef) {
        assert_eq!(bitmaps.get(r), None);
        assert_eq!(bitmaps.wants(), [r.blob]);
    }

    /// Whether `r` is asked of the server again.
    fn asked_again(bitmaps: &mut Bitmaps, r: &BitmapRef) -> bool {
        bitmaps.get(r).is_none() && bitmaps.wants() == [r.blob]
    }

    #[test]
    fn parts_join() {
        let mut bitmaps = Bitmaps::default();
        let (r, rgba, parts) = cut(16, 8, 3);
        asked(&mut bitmaps, &r);
        let of = parts.len() as u32;
        for (n, part) in parts.into_iter().enumerate() {
            assert_eq!(bitmaps.get(&r), None, "not before the last part");
            assert_eq!(bitmaps.part(r.blob, n as u32, of, part), Ok(()), "part {n} of {of}");
        }
        let got = bitmaps.get(&r).expect("joined once all parts came");
        assert_eq!((got.width, got.height), (16, 8));
        assert!(got.rgba[..] == rgba[..], "the parts in their order");
        assert_eq!(bitmaps.bytes(), rgba.len(), "kept once, as the whole picture");
        assert!(bitmaps.wants().is_empty(), "not asked again");
    }

    #[test]
    fn parts_join_in_any_order() {
        let mut bitmaps = Bitmaps::default();
        let (r, rgba, parts) = cut(16, 8, 4);
        asked(&mut bitmaps, &r);
        for n in [2, 0, 3, 1] {
            assert_eq!(bitmaps.part(r.blob, n, 4, parts[n as usize].clone()), Ok(()), "part {n}");
        }
        assert!(bitmaps.get(&r).expect("joined").rgba[..] == rgba[..], "in their numbers' order, not in the order they came");
    }

    #[test]
    fn parts_of_a_4k_picture_join() {
        // 3840×2160 at 4 bytes: 33 MB, more than the 16 MiB of a message.
        let mut bitmaps = Bitmaps::default();
        let (r, rgba, parts) = cut(3840, 2160, 8);
        asked(&mut bitmaps, &r);
        for (n, part) in parts.into_iter().enumerate() {
            assert_eq!(bitmaps.part(r.blob, n as u32, 8, part), Ok(()), "part {n}");
        }
        let got = bitmaps.get(&r).expect("a 4K picture is kept");
        assert_eq!((got.width, got.height, got.rgba.len()), (3840, 2160, rgba.len()));
    }

    #[test]
    fn a_single_part_is_the_whole_picture() {
        let mut bitmaps = Bitmaps::default();
        let (r, rgba, _) = cut(4, 4, 1);
        asked(&mut bitmaps, &r);
        assert_eq!(bitmaps.part(r.blob, 0, 1, rgba.clone()), Ok(()));
        assert!(bitmaps.get(&r).is_some());
    }

    #[test]
    fn parts_that_do_not_hash_are_refused_and_asked_again() {
        let mut bitmaps = Bitmaps::default();
        let (r, _, mut parts) = cut(16, 8, 2);
        asked(&mut bitmaps, &r);
        parts[1][0] ^= 1;
        assert_eq!(bitmaps.part(r.blob, 0, 2, parts[0].clone()), Ok(()));
        assert_eq!(bitmaps.part(r.blob, 1, 2, parts[1].clone()), Err(Refused::Hash(r.blob)), "joined, then checked as any pixels");
        assert!(asked_again(&mut bitmaps, &r));
    }

    #[test]
    fn parts_short_of_the_size_are_refused() {
        let mut bitmaps = Bitmaps::default();
        let (r, _, parts) = cut(16, 8, 2);
        asked(&mut bitmaps, &r);
        assert_eq!(bitmaps.part(r.blob, 0, 2, parts[0].clone()), Ok(()));
        let short = parts[1][..parts[1].len() - 4].to_vec();
        assert!(matches!(bitmaps.part(r.blob, 1, 2, short), Err(Refused::Size { width: 16, height: 8, .. })));
        assert!(asked_again(&mut bitmaps, &r));
    }

    #[test]
    fn parts_over_the_size_are_refused_before_the_last() {
        // Memory: a server that sends more than the picture holds is
        // stopped at the part that goes over, not after it sent them all.
        let mut bitmaps = Bitmaps::default();
        let (r, rgba, _) = cut(16, 8, 1);
        asked(&mut bitmaps, &r);
        assert_eq!(bitmaps.part(r.blob, 0, 3, rgba.clone()), Ok(()), "the whole size in the first of three");
        assert!(matches!(bitmaps.part(r.blob, 1, 3, vec![0; 4]), Err(Refused::Size { width: 16, height: 8, .. })), "one byte past the size is refused");
        assert!(asked_again(&mut bitmaps, &r));
    }

    #[test]
    fn parts_with_wrong_numbers_are_refused() {
        let (r, _, parts) = cut(16, 8, 2);
        let cases: [(&str, &[(u32, u32)]); 4] = [
            ("a part past the count", &[(2, 2)]),
            ("a count of none", &[(0, 0)]),
            ("the count changes", &[(0, 2), (1, 3)]),
            ("a part twice", &[(0, 2), (0, 2)]),
        ];
        for (what, sent) in cases {
            let mut bitmaps = Bitmaps::default();
            asked(&mut bitmaps, &r);
            let mut answers: Vec<Result<(), Refused>> = sent.iter().map(|&(part, of)| bitmaps.part(r.blob, part, of, parts[0].clone())).collect();
            let last = answers.pop().unwrap();
            assert!(answers.iter().all(Result::is_ok), "{what}: the parts before it are taken: {answers:?}");
            assert!(last.is_err(), "{what}: refused");
            assert!(asked_again(&mut bitmaps, &r), "{what}: asked again");
        }
    }

    #[test]
    fn a_part_of_a_picture_not_asked_for_is_refused() {
        let mut bitmaps = Bitmaps::default();
        let (r, _, parts) = cut(16, 8, 2);
        assert_eq!(bitmaps.part(r.blob, 0, 2, parts[0].clone()), Err(Refused::Unasked(r.blob)));
    }

    #[test]
    fn a_reconnect_or_missing_drops_the_parts_so_far() {
        let (r, rgba, parts) = cut(16, 8, 2);
        for missing in [false, true] {
            let what = if missing { "missing" } else { "reconnected" };
            let mut bitmaps = Bitmaps::default();
            asked(&mut bitmaps, &r);
            assert_eq!(bitmaps.part(r.blob, 0, 2, parts[0].clone()), Ok(()));
            if missing {
                bitmaps.missing(r.blob);
            } else {
                bitmaps.reconnected();
            }
            // Asked again: its parts start again.
            asked(&mut bitmaps, &r);
            assert_eq!(bitmaps.part(r.blob, 1, 2, parts[1].clone()), Ok(()), "{what}: a part of the new join");
            assert_eq!(bitmaps.get(&r), None, "{what}: the first part of before was dropped, the picture is not whole");
            assert_eq!(bitmaps.part(r.blob, 0, 2, parts[0].clone()), Ok(()), "{what}: the first part again");
            assert!(bitmaps.get(&r).is_some_and(|b| b.rgba[..] == rgba[..]), "{what}: joined from the new parts");
        }
    }

    // ---- T37: the pictures of app windows drawn from their scenes ----

    /// What came of `r`: asked for by a frame, then its pixels.
    fn bring(bitmaps: &mut Bitmaps, r: &BitmapRef, rgba: &[u8]) {
        assert_eq!(bitmaps.get(r), None, "not here before it came");
        bitmaps.arrived(r.blob, rgba.to_vec()).unwrap();
    }

    /// Whether `r` is here; marks it seen, so only as the last look.
    fn here(bitmaps: &mut Bitmaps, r: &BitmapRef) -> bool {
        bitmaps.get(r).is_some()
    }

    #[test]
    fn pinned_across_windows() {
        const A: SurfaceId = SurfaceId(1);
        const B: SurfaceId = SurfaceId(2);
        // Pictures of 2 × 2: 16 bytes each; room for two.
        let [p1, p2, p3, p4, p5] = [1, 2, 3, 4, 5].map(|i| picture(i, 2, 2));
        let mut bitmaps = Bitmaps::with_budget(2 * 16);
        // Window A's list shows p1, window B's p2: both drawn once.
        bitmaps.begin_frame();
        bitmaps.pin(A, &[p1.0.blob]);
        bitmaps.pin(B, &[p2.0.blob]);
        bring(&mut bitmaps, &p1.0, &p1.1);
        bring(&mut bitmaps, &p2.0, &p2.1);
        // Neither changes for a while (they are not drawn again), while the
        // screen's frames show other pictures: two of them over the budget.
        bitmaps.begin_frame();
        bring(&mut bitmaps, &p3.0, &p3.1);
        bitmaps.begin_frame();
        bring(&mut bitmaps, &p4.0, &p4.1);
        for _ in 0..10 {
            bitmaps.begin_frame();
            assert!(here(&mut bitmaps, &p4.0));
        }
        // The budget is one for the screen and the windows: the windows'
        // pictures count in it, so the screen's not shown longest went.
        assert_eq!(bitmaps.bytes(), 3 * 16, "p1 and p2 pinned, p4 on screen; p3 let go: {} bytes", bitmaps.bytes());
        assert!(here(&mut bitmaps, &p1.0), "p1, in window A's list, stays however many frames of the screen went by");
        assert!(here(&mut bitmaps, &p2.0), "p2, in window B's list, stays too: each window's pictures are pinned, not only the last one's");
        assert!(!here(&mut bitmaps, &p3.0), "p3, on no list and not on screen, went over the budget");

        // Window A's next list no longer shows p1: it goes as any other.
        bitmaps.pin(A, &[]);
        bitmaps.begin_frame();
        bitmaps.wants();
        bring(&mut bitmaps, &p5.0, &p5.1);
        bitmaps.begin_frame();
        assert!(here(&mut bitmaps, &p2.0), "B's picture stays");
        assert!(!here(&mut bitmaps, &p1.0), "p1, out of A's list, went over the budget");

        // Window B went: its picture is no longer pinned.
        bitmaps.unpin(B);
        for _ in 0..3 {
            bitmaps.begin_frame();
            assert!(here(&mut bitmaps, &p5.0));
        }
        bitmaps.wants();
        bring(&mut bitmaps, &p3.0, &p3.1);
        bitmaps.begin_frame();
        assert!(!here(&mut bitmaps, &p2.0), "p2, of a window that went, goes over the budget as any other");

        // Pinned pictures over the budget all stay: none of them goes.
        let mut tight = Bitmaps::with_budget(16);
        tight.begin_frame();
        tight.pin(A, &[p1.0.blob, p2.0.blob]);
        tight.pin(B, &[p3.0.blob]);
        for (r, rgba) in [&p1, &p2, &p3] {
            bring(&mut tight, r, rgba);
        }
        for _ in 0..5 {
            tight.begin_frame();
        }
        bring(&mut tight, &p4.0, &p4.1);
        tight.begin_frame();
        assert!([&p1, &p2, &p3].iter().all(|(r, _)| here(&mut tight, r)), "all three are on the windows' lists: kept over the budget");
    }
}
