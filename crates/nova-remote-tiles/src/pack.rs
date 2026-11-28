// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compressing a rectangle's pixels and back. zstd for text and interface
//! (the usual case), LZ4 for a fast link and a busy server; raw when
//! compressing does not make the bytes smaller (a photo, noise).
//! Decompression never allocates more than the rectangle's own pixels,
//! whatever the bytes claim.

use crate::Encoding;

/// How the encoder compresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Zstd { level: i32 },
    Lz4,
    Raw,
}

/// `raw` packed with `codec`, or raw if that is not smaller.
pub(crate) fn pack(codec: Codec, raw: &[u8]) -> (Encoding, Vec<u8>) {
    let packed = match codec {
        Codec::Zstd { level } => zstd::bulk::compress(raw, level).ok().map(|d| (Encoding::Zstd, d)),
        Codec::Lz4 => Some((Encoding::Lz4, lz4_flex::block::compress(raw))),
        Codec::Raw => None,
    };
    match packed {
        Some((encoding, data)) if data.len() < raw.len() => (encoding, data),
        _ => (Encoding::Raw, raw.to_vec()),
    }
}

/// The `len` bytes `data` packs with `encoding`.
pub(crate) fn unpack(encoding: Encoding, data: &[u8], len: usize) -> Result<Vec<u8>, String> {
    let out = match encoding {
        Encoding::Raw => data.to_vec(),
        Encoding::Zstd => zstd::bulk::decompress(data, len).map_err(|e| format!("zstd: {e}"))?,
        Encoding::Lz4 => lz4_flex::block::decompress(data, len).map_err(|e| format!("lz4: {e}"))?,
    };
    if out.len() != len {
        return Err(format!("{} bytes instead of {len}", out.len()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_codec_comes_back() {
        let text: Vec<u8> = (0..64 * 64 * 4).map(|i| if i % 37 < 5 { 200 } else { 30 }).collect();
        for codec in [Codec::Zstd { level: 1 }, Codec::Lz4, Codec::Raw] {
            let (enc, data) = pack(codec, &text);
            assert_eq!(unpack(enc, &data, text.len()).unwrap(), text, "{codec:?}");
            if codec != Codec::Raw {
                assert!(data.len() < text.len() / 4, "{codec:?}: {} bytes", data.len());
            }
        }
    }

    #[test]
    fn noise_goes_raw() {
        let mut x = 0x1234_5678_u32;
        let noise: Vec<u8> = (0..4096)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        assert_eq!(pack(Codec::Zstd { level: 3 }, &noise).0, Encoding::Raw);
    }

    #[test]
    fn a_lying_size_is_an_error_not_an_allocation() {
        let (enc, data) = pack(Codec::Zstd { level: 1 }, &[9; 4096]);
        assert!(unpack(enc, &data, 100).is_err(), "more bytes than the rectangle");
        assert!(unpack(enc, &data, 1 << 20).is_err(), "fewer bytes than the rectangle");
        assert!(unpack(Encoding::Lz4, &[0xff; 16], 4096).is_err());
        assert!(unpack(Encoding::Raw, &[0; 3], 4).is_err());
    }
}
