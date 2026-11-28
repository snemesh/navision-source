// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frame budget before parsing (b2-minimal-contract.md §7): the 4-byte length header is checked before the body is
//! read or allocated. Nesting needs no counter here: the candidate binary codec (`nova_phone::app::codec`) has no
//! recursive value type, so a frame's depth is fixed by its grammar (docs/phone/b2-owner-adapter.md). A refusal
//! closes the connection (D-G).
use nova_phone::app::MAX_FRAME;

/// Largest encoded signed document: the codec's own bound plus the 64-byte signature (`nova_phone::app::decode`).
pub(crate) const MAX_ENCODED: usize = MAX_FRAME + 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameRefusal { Empty, Size }

/// The length a big-endian header announces, refused before the body is read; `max` may be smaller before
/// authentication than after it.
pub(crate) fn length(header: [u8; 4], max: usize) -> Result<usize, FrameRefusal> {
    let n = u32::from_be_bytes(header) as usize;
    if n == 0 { return Err(FrameRefusal::Empty); }
    if n > max { return Err(FrameRefusal::Size); }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_is_refused_before_the_body_is_read() {
        assert_eq!(length(1024u32.to_be_bytes(), MAX_ENCODED), Ok(1024));
        assert_eq!(length((MAX_ENCODED as u32).to_be_bytes(), MAX_ENCODED), Ok(MAX_ENCODED));
        assert_eq!(length((MAX_ENCODED as u32 + 1).to_be_bytes(), MAX_ENCODED), Err(FrameRefusal::Size));
        assert_eq!(length(u32::MAX.to_be_bytes(), MAX_ENCODED), Err(FrameRefusal::Size));
        assert_eq!(length([0; 4], MAX_ENCODED), Err(FrameRefusal::Empty));
        assert_eq!(length(257u32.to_be_bytes(), 256), Err(FrameRefusal::Size), "a smaller pre-auth budget is honoured");
    }

    #[test]
    fn the_codec_bound_matches_the_owner_bound() {
        // A frame one byte over the owner's bound is also refused by the codec itself: the two never disagree.
        assert!(nova_phone::app::decode(&vec![0; MAX_ENCODED + 1]).is_err());
    }
}
