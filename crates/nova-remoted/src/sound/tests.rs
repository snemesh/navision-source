// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pure rules of the capture: pw-record's arguments, the format the
//! server picks from a client's `hears`, and cutting the pipe into chunks
//! of that format.

use super::*;
use nova_remote_protocol::{
    audio::{chunk_bytes, Format, CHUNK_BYTES, PCM},
    scene::Lenient,
};

const CHUNK: usize = CHUNK_BYTES as usize;

/// 20 ms of stereo s16 at 44.1 kHz: 882 samples × 2 channels × 2 bytes.
const CHUNK_44K: usize = 3528;

const CD: Format = Format::Pcm16 { rate: 44_100, channels: 2 };

/// The bytes of a capture from its start: no two chunks alike.
fn stream(len: usize) -> Vec<u8> {
    (0..len).map(|k| (k % 251) as u8).collect()
}

fn known(formats: &[Format]) -> Vec<Lenient<Format>> {
    formats.iter().copied().map(Lenient::Known).collect()
}

// ------------------------------------------------------------ arguments

#[test]
fn pw_record_reads_the_monitor_as_nova_recd_does() {
    // As `nova-recd/src/audio/capture.rs` `args(Source::System)`: 48 kHz
    // stereo s16, 20 ms, the monitor of the default output, to stdout, and
    // no --media-name (pw-record 1.6 exits on it).
    assert_eq!(args(48_000), ["--raw", "--format=s16", "--latency=20ms", "--rate=48000", "--channels=2", "-P", "{ stream.capture.sink = true }", "-"]);
}

#[test]
fn pw_record_takes_the_rate_the_client_asked_for() {
    // PipeWire resamples the monitor to the client's rate; the rest stays.
    assert_eq!(args(44_100), ["--raw", "--format=s16", "--latency=20ms", "--rate=44100", "--channels=2", "-P", "{ stream.capture.sink = true }", "-"]);
    assert!(args(96_000).contains(&"--rate=96000".to_string()));
    assert_eq!(args(96_000).iter().filter(|a| a.starts_with("--rate=")).count(), 1, "one rate: {:?}", args(96_000));
}

// ---------------------------------------------------- picking a format

#[test]
fn pcm_is_picked_as_before() {
    assert_eq!(pick(&known(&[PCM])), Some(PCM));
}

#[test]
fn a_rate_of_the_clients_device_is_picked() {
    assert_eq!(pick(&known(&[CD])), Some(CD));
}

#[test]
fn nothing_heard_picks_nothing() {
    assert_eq!(pick(&[]), None, "an older client names nothing");
    assert_eq!(pick(&[Lenient::Unknown]), None, "a format this build does not know");
}

#[test]
fn only_stereo_is_produced() {
    for channels in [0, 1, 6, 8] {
        let format = Format::Pcm16 { rate: 44_100, channels };
        assert_eq!(pick(&known(&[format])), None, "{channels} channels");
    }
}

#[test]
fn rates_from_8_to_192_khz_are_produced() {
    for rate in [8_000, 16_000, 22_050, 44_100, 48_000, 88_200, 96_000, 192_000] {
        let format = Format::Pcm16 { rate, channels: 2 };
        assert_eq!(pick(&known(&[format])), Some(format), "{rate} Hz");
    }
    for rate in [0, 1, 7_999, 192_001, 384_000, u32::MAX] {
        let format = Format::Pcm16 { rate, channels: 2 };
        assert_eq!(pick(&known(&[format])), None, "{rate} Hz is out of range");
    }
}

#[test]
fn the_first_format_the_server_can_make_wins() {
    let six = Format::Pcm16 { rate: 44_100, channels: 6 };
    assert_eq!(pick(&known(&[six, CD])), Some(CD), "six channels are passed over");
    assert_eq!(pick(&known(&[CD, PCM])), Some(CD), "the client's order, not the server's liking");
    assert_eq!(pick(&known(&[PCM, CD])), Some(PCM));
    assert_eq!(pick(&[Lenient::Unknown, Lenient::Known(CD)]), Some(CD), "an unknown format is passed over");
    let too_fast = Format::Pcm16 { rate: 384_000, channels: 2 };
    assert_eq!(pick(&known(&[too_fast, six, PCM])), Some(PCM));
}

// -------------------------------------------------------------- cutting

#[test]
fn pieces_of_a_pipe_make_whole_chunks_and_keep_the_rest() {
    let bytes = stream(1000 + 5000 + 1680);
    let mut rest = Vec::new();

    let chunks = cut(&mut rest, &bytes[..1000], CHUNK);
    assert!(chunks.is_empty(), "1000 bytes are not a chunk yet");
    assert_eq!(rest.len(), 1000);

    let chunks = cut(&mut rest, &bytes[1000..6000], CHUNK);
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0] == bytes[..CHUNK], "the first chunk is the first 3840 bytes");
    assert_eq!(rest.len(), 6000 - CHUNK);

    let chunks = cut(&mut rest, &bytes[6000..], CHUNK);
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0] == bytes[CHUNK..2 * CHUNK], "the second chunk goes on where the first ended");
    assert!(rest.is_empty(), "7680 bytes are two chunks and nothing over");
}

#[test]
fn one_big_read_makes_several_chunks() {
    let bytes = stream(3 * CHUNK + 5);
    let mut rest = Vec::new();
    let chunks = cut(&mut rest, &bytes, CHUNK);
    assert_eq!(chunks.len(), 3);
    for (i, chunk) in chunks.iter().enumerate() {
        assert_eq!(chunk.len(), CHUNK);
        assert!(chunk[..] == bytes[i * CHUNK..(i + 1) * CHUNK], "chunk {i}");
    }
    assert_eq!(rest, bytes[3 * CHUNK..]);
}

#[test]
fn nothing_read_makes_nothing() {
    let mut rest = vec![1, 2, 3];
    assert!(cut(&mut rest, &[], CHUNK).is_empty());
    assert_eq!(rest, [1, 2, 3]);
}

#[test]
fn a_chunk_exactly_leaves_no_rest() {
    let bytes = stream(CHUNK);
    let mut rest = Vec::new();
    let chunks = cut(&mut rest, &bytes, CHUNK);
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0] == bytes, "the chunk is the bytes as they came");
    assert!(rest.is_empty());
}

#[test]
fn at_44_1_khz_a_chunk_is_3528_bytes() {
    assert_eq!(chunk_bytes(CD), CHUNK_44K);
    // 3840 bytes at 44.1 kHz: one chunk and 312 over, not one 48 kHz chunk.
    let bytes = stream(CHUNK + 2 * CHUNK_44K);
    let mut rest = Vec::new();
    let chunks = cut(&mut rest, &bytes[..CHUNK], CHUNK_44K);
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0] == bytes[..CHUNK_44K], "the first 3528 bytes");
    assert_eq!(rest.len(), CHUNK - CHUNK_44K);

    let chunks = cut(&mut rest, &bytes[CHUNK..], CHUNK_44K);
    assert_eq!(chunks.len(), 2);
    for (i, chunk) in chunks.iter().enumerate() {
        let at = (i + 1) * CHUNK_44K;
        assert!(chunk[..] == bytes[at..at + CHUNK_44K], "chunk {} follows on", i + 1);
    }
    assert_eq!(rest, bytes[3 * CHUNK_44K..], "what is short of a chunk stays");
}
