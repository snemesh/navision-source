// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The parameter sets (VPS, SPS, PPS) a key frame of the encoder carries
//! in its own bytes, pulled out for the file's header.
//!
//! The encoder's global header is made when it opens, before the driver
//! has encoded anything, and the driver may then write other ones into the
//! stream: Mesa's radeonsi writes its HEVC PPS with dependent slice
//! segments and another initial QP when the colours are converted on the
//! GPU. An `hvc1` file keeps only the header's sets, so a player decoded
//! every picture with the wrong PPS: a green screen with a strip of the
//! picture at the top (2026-11-16). The sets the first key frame carries
//! are the ones its slices were encoded with.

/// Which codec's NAL unit types to look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    H264,
    Hevc,
}

impl Kind {
    /// Whether a NAL unit starting with `head` is a parameter set.
    fn is_parameter_set(self, head: u8) -> bool {
        match self {
            // SPS 7, PPS 8.
            Kind::H264 => matches!(head & 0x1f, 7 | 8),
            // VPS 32, SPS 33, PPS 34.
            Kind::Hevc => matches!((head >> 1) & 0x3f, 32..=34),
        }
    }
}

/// The parameter sets in Annex B `data` (start-code prefixed), in their
/// order, each behind a 4-byte start code; empty if it has none.
pub fn parameter_sets(kind: Kind, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for nal in units(data) {
        if nal.first().is_some_and(|&h| kind.is_parameter_set(h)) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(nal);
        }
    }
    out
}

/// The NAL units of Annex B `data`, without their start codes and the
/// zero bytes before the next one.
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts.iter().skip(1).map(|&s| s - 3).chain(std::iter::once(data.len())).collect();
    starts.into_iter().zip(ends).map(move |(s, e)| {
        let mut e = e;
        while e > s && data[e - 1] == 0 {
            e -= 1;
        }
        &data[s..e]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hevc_sets_come_out_of_a_key_frame_and_its_slice_stays() {
        // VPS (32), SPS (33), PPS (34) with 4- and 3-byte start codes, then
        // an IDR slice (19).
        let frame = [
            0, 0, 0, 1, 0x40, 0x01, 0xaa, //
            0, 0, 0, 1, 0x42, 0x01, 0xbb, 0xcc, //
            0, 0, 1, 0x44, 0x01, 0xdd, 0x00, //
            0, 0, 1, 0x26, 0x01, 0xee, 0xff,
        ];
        assert_eq!(
            parameter_sets(Kind::Hevc, &frame),
            [0, 0, 0, 1, 0x40, 0x01, 0xaa, 0, 0, 0, 1, 0x42, 0x01, 0xbb, 0xcc, 0, 0, 0, 1, 0x44, 0x01, 0xdd]
        );
    }

    #[test]
    fn h264_sets_come_out_and_a_frame_without_them_gives_none() {
        let frame = [0, 0, 0, 1, 0x67, 0x64, 0x1f, 0, 0, 0, 1, 0x68, 0xee, 0, 0, 0, 1, 0x65, 0x88];
        assert_eq!(parameter_sets(Kind::H264, &frame), [0, 0, 0, 1, 0x67, 0x64, 0x1f, 0, 0, 0, 1, 0x68, 0xee]);
        // A P slice only.
        assert!(parameter_sets(Kind::H264, &[0, 0, 0, 1, 0x41, 0x9a]).is_empty());
        assert!(parameter_sets(Kind::Hevc, &[0, 0, 0, 1, 0x02, 0x01, 0xd0]).is_empty());
        assert!(parameter_sets(Kind::Hevc, &[]).is_empty());
    }
}
