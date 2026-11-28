// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Audio as it arrives, WAV or raw: the first bytes say which. A WAV header
//! gives the format (16-bit PCM only) and is dropped; its sizes are ignored,
//! since a streamed WAV cannot know them. Without a header the bytes are raw
//! s16le in the speaker's own format. Samples come out whole frames only.

use super::Pcm;

/// The longest WAV header accepted before the samples (with odd chunks
/// such as `LIST` before `data`).
const MAX_HEADER: usize = 64 << 10;

#[derive(Debug)]
enum State {
    /// Too few bytes yet to tell WAV from raw.
    Sniffing,
    /// A WAV header, read up to its `data` chunk.
    Header { pcm: Option<Pcm> },
    /// Samples in `pcm`.
    Samples(Pcm),
}

#[derive(Debug)]
pub struct Decoder {
    fallback: Pcm,
    state: State,
    /// Bytes held back: a header not read through, or a partial frame.
    held: Vec<u8>,
    emitted: bool,
}

impl Decoder {
    /// `fallback`: the format of raw audio without a header.
    pub fn new(fallback: Pcm) -> Self {
        Self { fallback, state: State::Sniffing, held: Vec::new(), emitted: false }
    }

    /// The format, once known.
    pub fn format(&self) -> Option<Pcm> {
        match self.state {
            State::Samples(pcm) => Some(pcm),
            _ => None,
        }
    }

    /// Takes `bytes` in; returns the whole frames among them (in [`Self::format`]).
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.held.extend_from_slice(bytes);
        if matches!(self.state, State::Sniffing) {
            if self.held.len() < 4 {
                return Ok(Vec::new());
            }
            self.state = if self.held.starts_with(b"RIFF") { State::Header { pcm: None } } else { State::Samples(self.fallback) };
        }
        if let State::Header { .. } = self.state {
            match self.header()? {
                Some(pcm) => self.state = State::Samples(pcm),
                None => return Ok(Vec::new()),
            }
        }
        let State::Samples(pcm) = self.state else { return Ok(Vec::new()) };
        let frame = frame_bytes(pcm);
        let whole = self.held.len() / frame * frame;
        self.emitted |= whole != 0;
        let rest = self.held.split_off(whole);
        Ok(std::mem::replace(&mut self.held, rest))
    }

    /// The audio ended: whether it held any audio at all. A short raw answer
    /// (under 4 bytes) still counts if it contains a whole frame.
    pub fn finish(&mut self) -> Result<bool, String> {
        match self.state {
            State::Sniffing if self.held.len() < frame_bytes(self.fallback) => Ok(false),
            State::Sniffing => {
                self.state = State::Samples(self.fallback);
                Ok(true)
            }
            State::Header { .. } => Err("Ответ сервера голоса оборвался на заголовке WAV".into()),
            State::Samples(pcm) => Ok(self.emitted || self.held.len() >= frame_bytes(pcm)),
        }
    }

    /// Reads the header in `held`: the format once the `data` chunk starts
    /// (the header is then dropped), `None` while more is needed.
    fn header(&mut self) -> Result<Option<Pcm>, String> {
        let State::Header { pcm } = &mut self.state else { return Ok(None) };
        let h = &self.held;
        if h.len() < 12 {
            return Ok(None);
        }
        if &h[8..12] != b"WAVE" {
            return Err("Сервер голоса прислал не WAV".into());
        }
        let mut at = 12;
        loop {
            if h.len() < at + 8 {
                break;
            }
            let id = &h[at..at + 4];
            let size = u32::from_le_bytes([h[at + 4], h[at + 5], h[at + 6], h[at + 7]]) as usize;
            if id == b"data" {
                let pcm = pcm.ok_or("В WAV нет описания формата")?;
                self.held.drain(..at + 8);
                return Ok(Some(pcm));
            }
            let body = at + 8;
            // Chunks are padded to an even length.
            let next = body.saturating_add(size).saturating_add(size & 1);
            if id == b"fmt " {
                if h.len() < body + 16 {
                    break;
                }
                let tag = u16::from_le_bytes([h[body], h[body + 1]]);
                let channels = u16::from_le_bytes([h[body + 2], h[body + 3]]);
                let rate = u32::from_le_bytes([h[body + 4], h[body + 5], h[body + 6], h[body + 7]]);
                let bits = u16::from_le_bytes([h[body + 14], h[body + 15]]);
                // 1: PCM; 0xFFFE: extensible, PCM in practice for 16-bit speech.
                if !matches!(tag, 1 | 0xFFFE) || bits != 16 || channels == 0 || rate == 0 {
                    return Err(format!("Голос прислал звук, который не умею играть (формат {tag}, {bits} бит)"));
                }
                *pcm = Some(Pcm { rate, channels });
            }
            if h.len() < next {
                break;
            }
            at = next;
        }
        if self.held.len() > MAX_HEADER {
            return Err("Слишком длинный заголовок WAV".into());
        }
        Ok(None)
    }
}

fn frame_bytes(pcm: Pcm) -> usize {
    2 * usize::from(pcm.channels.max(1))
}

/// A WAV header for raw audio of `pcm` with its sizes left open (a stream);
/// `extra_chunk` puts a chunk before `fmt ` as some writers do.
pub fn wav_header(pcm: Pcm, extra_chunk: bool) -> Vec<u8> {
    let mut h = b"RIFF\xff\xff\xff\xffWAVE".to_vec();
    if extra_chunk {
        h.extend_from_slice(b"LIST\x03\x00\x00\x00abc\x00");
    }
    h.extend_from_slice(b"fmt \x10\x00\x00\x00");
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&pcm.channels.to_le_bytes());
    h.extend_from_slice(&pcm.rate.to_le_bytes());
    h.extend_from_slice(&(pcm.rate * 2 * u32::from(pcm.channels)).to_le_bytes());
    h.extend_from_slice(&(2 * pcm.channels).to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data\xff\xff\xff\xff");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: Pcm = Pcm { rate: 24_000, channels: 1 };

    #[test]
    fn a_wav_header_gives_the_format_and_goes_byte_by_byte_too() {
        let pcm = Pcm { rate: 22_050, channels: 2 };
        let mut stream = wav_header(pcm, true);
        stream.extend_from_slice(&[1, 0, 2, 0, 3, 0, 4, 0, 5, 0]);
        // Whole at once.
        let mut d = Decoder::new(RAW);
        assert_eq!(d.feed(&stream).unwrap(), [1, 0, 2, 0, 3, 0, 4, 0], "whole frames only");
        assert_eq!(d.format(), Some(pcm));
        assert_eq!(d.feed(&[6, 0, 7, 0]).unwrap(), [5, 0, 6, 0]);
        // One byte at a time: the same samples.
        let mut d = Decoder::new(RAW);
        let mut out = Vec::new();
        for b in &stream {
            out.extend(d.feed(&[*b]).unwrap());
        }
        assert_eq!(out, [1, 0, 2, 0, 3, 0, 4, 0]);
        assert_eq!(d.finish(), Ok(true));
    }

    #[test]
    fn without_a_header_the_bytes_are_raw() {
        let mut d = Decoder::new(RAW);
        assert_eq!(d.feed(&[9, 0]).unwrap(), Vec::<u8>::new(), "too few to tell");
        assert_eq!(d.feed(&[8, 0, 7]).unwrap(), [9, 0, 8, 0]);
        assert_eq!(d.format(), Some(RAW));
        let mut short = Decoder::new(RAW);
        short.feed(&[1, 2]).unwrap();
        assert_eq!(short.finish(), Ok(true), "a tiny raw answer");
        assert_eq!(short.format(), Some(RAW));
        assert_eq!(Decoder::new(RAW).finish(), Ok(false), "nothing at all");
    }

    #[test]
    fn audio_without_a_complete_frame_is_empty() {
        for bytes in [wav_header(RAW, false), [wav_header(RAW, false), vec![1]].concat(), vec![1]] {
            let mut d = Decoder::new(RAW);
            assert!(d.feed(&bytes).unwrap().is_empty());
            assert_eq!(d.finish(), Ok(false));
        }
    }

    #[test]
    fn audio_it_cannot_play_is_an_error() {
        let mut eight_bit = wav_header(RAW, false);
        eight_bit[34] = 8;
        assert!(Decoder::new(RAW).feed(&eight_bit).unwrap_err().contains("8 бит"));
        assert!(Decoder::new(RAW).feed(b"RIFF\0\0\0\0AVI LIST").is_err());
        let mut cut = Decoder::new(RAW);
        cut.feed(&wav_header(RAW, false)[..20]).unwrap();
        assert!(cut.finish().is_err());
        let mut no_fmt = b"RIFF\0\0\0\0WAVE".to_vec();
        no_fmt.extend_from_slice(b"data\0\0\0\0");
        assert!(Decoder::new(RAW).feed(&no_fmt).is_err());
    }
}
