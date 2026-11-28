// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sound of the server, on the `Audio` stream ([`crate::channel::Channel::Audio`]):
//! one uni stream server → client of [`ToClient`] frames, 20 ms each. A client
//! names the formats it can play in [`crate::hello::Peer::hears`]; the server
//! sends only a format the client named, so a client that names none gets no
//! stream at all.

use serde::{Deserialize, Serialize};

/// How the samples of a chunk are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// Signed 16-bit little-endian samples, the channels interleaved.
    Pcm16 { rate: u32, channels: u8 },
}

/// Server → client, on the `Audio` stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToClient {
    /// One piece of sound. `seq` counts chunks from the start of the
    /// capture, so a gap shows how many the server dropped.
    Chunk {
        seq: u64,
        format: Format,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
}

/// Samples per second per channel.
pub const RATE: u32 = 48_000;

/// Stereo.
pub const CHANNELS: u8 = 2;

/// The length of one chunk: what pw-record with `--latency=20ms` gives at a time.
pub const CHUNK_MS: u32 = 20;

/// The bytes of one chunk: 960 samples × 2 channels × 2 bytes.
pub const CHUNK_BYTES: u32 = RATE / 1000 * CHUNK_MS * CHANNELS as u32 * 2;

/// The one format this build sends and plays.
pub const PCM: Format = Format::Pcm16 { rate: RATE, channels: CHANNELS };

/// The bytes of 20 ms of `format`: whole samples of every channel, the
/// samples per channel rounded down (44.1 kHz: 882 × 2 × 2 = 3528).
pub fn chunk_bytes(format: Format) -> usize {
    match format {
        Format::Pcm16 { rate, channels } => rate as usize * CHUNK_MS as usize / 1000 * channels as usize * 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    fn chunk(seq: u64) -> ToClient {
        let data: Vec<u8> = (0..CHUNK_BYTES as usize).map(|i| (i * 7 + seq as usize) as u8).collect();
        ToClient::Chunk { seq, format: PCM, data }
    }

    #[test]
    fn a_chunk_is_twenty_ms_of_stereo_s16_at_48k() {
        assert_eq!(RATE as usize, 48_000);
        assert_eq!(CHANNELS as usize, 2);
        assert_eq!(CHUNK_MS as usize, 20);
        assert_eq!(CHUNK_BYTES as usize, 3840);
        assert_eq!(CHUNK_BYTES as usize, RATE as usize / 1000 * CHUNK_MS as usize * CHANNELS as usize * 2);
        assert_eq!(PCM, Format::Pcm16 { rate: 48_000, channels: 2 });
        match PCM {
            Format::Pcm16 { rate, channels } => {
                assert_eq!(rate as usize, RATE as usize);
                assert_eq!(channels as usize, CHANNELS as usize);
            }
            #[allow(unreachable_patterns)] // one format today; the arm is for those to come
            _ => panic!("PCM is Pcm16"),
        }
    }

    #[test]
    fn a_chunk_is_twenty_ms_of_its_format() {
        assert_eq!(chunk_bytes(PCM), 3840);
        assert_eq!(chunk_bytes(PCM), CHUNK_BYTES as usize);
        // 882 samples × 2 channels × 2 bytes, not 44 × 20 × 4 = 3520.
        assert_eq!(chunk_bytes(Format::Pcm16 { rate: 44_100, channels: 2 }), 3528);
        assert_eq!(chunk_bytes(Format::Pcm16 { rate: 96_000, channels: 2 }), 7680);
        assert_eq!(chunk_bytes(Format::Pcm16 { rate: 8_000, channels: 2 }), 640);
        assert_eq!(chunk_bytes(Format::Pcm16 { rate: 192_000, channels: 2 }), 15_360);
        assert_eq!(chunk_bytes(Format::Pcm16 { rate: 48_000, channels: 1 }), 1920, "the channels count");
    }

    #[test]
    fn a_chunk_is_whole_samples_of_every_channel() {
        for rate in [8_000, 11_025, 22_050, 44_100, 48_000, 88_200, 176_400, 192_000] {
            let bytes = chunk_bytes(Format::Pcm16 { rate, channels: 2 });
            assert_eq!(bytes % 4, 0, "{rate} Hz: {bytes} bytes split a stereo sample");
            let exact = rate as usize * 20 * 4 / 1000;
            assert!(bytes <= exact && exact - bytes < 4, "{rate} Hz: {bytes} bytes are not 20 ms ({exact})");
        }
    }

    #[test]
    fn a_chunk_crosses_the_wire_unchanged() {
        let mut frames = wire::Frames::new();
        let first = chunk(0);
        let second = chunk(1);
        frames.push(&wire::frame(&first).unwrap());
        frames.push(&wire::frame(&second).unwrap());
        assert_eq!(frames.read::<ToClient>(), Some(Ok(first)));
        let back = frames.read::<ToClient>();
        assert_eq!(back, Some(Ok(second)));
        assert!(frames.read::<ToClient>().is_none());
        let Some(Ok(ToClient::Chunk { seq, format, data })) = back else { unreachable!() };
        assert_eq!(seq, 1);
        assert_eq!(format, PCM);
        assert_eq!(data.len(), 3840);
    }

    #[test]
    fn a_chunk_arrives_in_pieces() {
        // A QUIC stream gives the frame in arbitrary pieces.
        let sent = chunk(9);
        let bytes = wire::frame(&sent).unwrap();
        let mut frames = wire::Frames::new();
        let (a, b) = bytes.split_at(1000);
        frames.push(a);
        assert!(frames.read::<ToClient>().is_none(), "half a frame is not a message");
        frames.push(b);
        assert_eq!(frames.read::<ToClient>(), Some(Ok(sent)));
    }

    #[test]
    fn the_samples_go_as_bytes_not_as_a_list_of_numbers() {
        let encoded = wire::encode(&chunk(3)).unwrap();
        // A CBOR array of 3840 numbers would take up to twice as much.
        assert!(encoded.len() < 3840 + 64, "chunk is {} bytes on the wire", encoded.len());
        let value: ciborium::Value = wire::decode(&encoded).unwrap();
        fn find_bytes(v: &ciborium::Value) -> Option<usize> {
            match v {
                ciborium::Value::Bytes(b) => Some(b.len()),
                ciborium::Value::Map(m) => m.iter().find_map(|(_, v)| find_bytes(v)),
                ciborium::Value::Array(a) => a.iter().find_map(find_bytes),
                _ => None,
            }
        }
        assert_eq!(find_bytes(&value), Some(3840), "data is a CBOR byte string: {value:?}");
    }

    #[test]
    fn an_empty_chunk_still_reads() {
        let empty = ToClient::Chunk { seq: u64::MAX, format: PCM, data: vec![] };
        let back: ToClient = wire::decode(&wire::encode(&empty).unwrap()).unwrap();
        assert_eq!(back, empty);
    }
}
