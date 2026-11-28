// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture's sizes come from the wire: sizes whose bytes overflow
//! (2^31 × 2^31 × 4 = 2^64) are refused as not their size, not a panic
//! (debug) or an empty payload taken as 2^62 pixels (release, wrapped to 0).

use nova_remote_client::Bitmaps;
use nova_remote_protocol::scene::BitmapRef;
use nova_remote_protocol::BlobId;

#[test]
fn a_picture_whose_size_overflows_is_refused() {
    let mut b = Bitmaps::default();
    let blob = BlobId::of(&[]);
    let r = BitmapRef { width: 1 << 31, height: 1 << 31, blob };
    assert!(b.get(&r).is_none());
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.arrived(blob, Vec::new())));
    let got = got.expect("Bitmaps::arrived panicked on a size from the wire");
    assert!(got.is_err(), "an empty payload taken as a 2^31×2^31 picture: {got:?}");
    // Its parts too.
    assert!(b.get(&r).is_none());
    let part = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.part(blob, 0, 2, vec![0; 4])));
    assert!(part.expect("Bitmaps::part panicked on a size from the wire").is_err());
}
