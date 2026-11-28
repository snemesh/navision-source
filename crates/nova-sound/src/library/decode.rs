// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A library file made into what an event plays ([`decode`]): read with
//! symphonia, made mono at [`RATE`], cut to its [`Clip`]'s length, faded
//! out and brought to one loudness ([`shape`]), so a whisper and a
//! trailer's boom sit beside the synthesized clicks.

use super::Clip;
use crate::RATE;
use std::{fs::File, path::Path};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// The loudness a library sound is brought to, as RMS over what it plays:
/// about the synthesized desktop swipe's («Мягкий», ≈0.0095 over its
/// length). Measured in a sandbox on 36 files at 0.9 s: within −4…+4 dB
/// of the swipe, where 0.03 put every one 7–15 dB over it.
const TARGET_RMS: f32 = 0.008;
/// Its peak at most: no higher than a press's click (≈ −28 dBFS at the
/// volume of 0.39), so a trailer hit never jumps out.
const MAX_PEAK: f32 = 0.1;
/// The longest fade at the end of a cut sound; a short one fades over
/// [`FADE_SHARE`] of itself.
const MAX_FADE: f32 = 0.3;
const FADE_SHARE: f32 = 0.3;
/// Where a file starts to be heard, as a part of its peak (-30 dB): what
/// comes before this is a pause before an event's sound, heard as lateness.
/// Many effects open on half a second of nothing or of barely anything.
const HEARD_FROM: f32 = 0.03;
/// How long before that the sound is taken from, so its onset stays, in seconds.
const LEAD_KEPT: f32 = 0.005;
/// The most that is taken off a file's start, in seconds: a slow swell of
/// many seconds is still played from where it is first heard in this much.
const MAX_LEAD: f32 = 2.0;
/// Cutting into a swell, it comes in over this much, without a click.
const LEAD_FADE: f32 = 0.003;
/// The sample rates a file is played at, a second: telephone audio's 8 kHz
/// down to 1 kHz, studio 768 kHz up. Outside them the header is broken: 0
/// divides by nothing, 1 would be resampled into hundreds of millions of
/// samples, 4 GHz would reserve gigabytes before the first packet.
const RATES: std::ops::RangeInclusive<u32> = 1_000..=768_000;

/// Why a file cannot be played.
#[derive(Debug)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Error> for DecodeError {
    fn from(e: Error) -> Self {
        DecodeError(e.to_string())
    }
}

/// The file opened for reading: its packets and its default track.
fn open(path: &Path) -> Result<(Box<dyn FormatReader>, u32), DecodeError> {
    let file = File::open(path).map_err(|e| DecodeError(format!("{}: {e}", path.display())))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    // symphonia panics on some broken headers (a WAV of 0 samples a second
    // asserts in `TimeBase::new`): that is this file's error, not the end
    // of the library's scan.
    let probe = || symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default());
    let probed = nova_panic::catch(probe).ok_or_else(|| DecodeError(format!("{}: a broken header", path.display())))??;
    let track = probed.format.default_track().ok_or_else(|| DecodeError("no sound in the file".into()))?;
    match track.codec_params.sample_rate {
        Some(rate) if !RATES.contains(&rate) => return Err(DecodeError(format!("{}: {rate} samples a second", path.display()))),
        _ => {}
    }
    let id = track.id;
    Ok((probed.format, id))
}

/// How long the file at `path` plays, where its header says.
pub(super) fn probe_secs(path: &Path) -> Option<f32> {
    let (format, id) = open(path).ok()?;
    let p = &format.tracks().iter().find(|t| t.id == id)?.codec_params;
    Some(p.n_frames? as f32 / p.sample_rate? as f32)
}

/// What `clip` plays: mono at [`RATE`], shaped by [`shape`]. Reads and
/// decodes the file, a few milliseconds a second of it: not on a thread
/// that has a frame or a sound to keep up with.
pub fn decode(clip: &Clip) -> Result<Vec<f32>, DecodeError> {
    let (mut format, id) = open(&clip.path)?;
    let params = format.tracks().iter().find(|t| t.id == id).map(|t| t.codec_params.clone()).ok_or_else(|| DecodeError("no track".into()))?;
    let rate = params.sample_rate.ok_or_else(|| DecodeError("no sample rate".into()))?;
    let mut decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
    // A little more than the clip, so its fade has what to fade, and the
    // pause its start may lose.
    let want = ((clip.len() + MAX_LEAD) * rate as f32) as usize + 1;
    let mut mono: Vec<f32> = Vec::with_capacity(want);
    while mono.len() < want {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(a) => a,
            // A damaged packet: skip it, as players do.
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *audio.spec();
        let channels = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
        buf.copy_interleaved_ref(audio);
        mono.extend(buf.samples().chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
    }
    if mono.is_empty() {
        return Err(DecodeError("the file has no samples".into()));
    }
    Ok(shape(&mono, rate, clip.len(), clip.fade))
}

/// `pcm` at `rate` made into an event's sound: at [`RATE`], from where it
/// starts to be heard ([`heard_from`]), `len` seconds of it, faded out over its end if `fade` and it was cut, at one
/// loudness ([`TARGET_RMS`], peaks under [`MAX_PEAK`]).
pub fn shape(pcm: &[f32], rate: u32, len: f32, fade: bool) -> Vec<f32> {
    let mut out = resample(pcm, rate, RATE);
    let from = heard_from(&out);
    out.drain(..from);
    if from > 0 {
        let n = ((LEAD_FADE * RATE as f32) as usize).min(out.len());
        for (i, s) in out[..n].iter_mut().enumerate() {
            *s *= i as f32 / n as f32;
        }
    }
    let keep = ((len * RATE as f32) as usize).min(out.len());
    let cut = keep < out.len();
    out.truncate(keep);
    if fade && cut {
        let n = ((len * FADE_SHARE).min(MAX_FADE) * RATE as f32) as usize;
        let start = out.len().saturating_sub(n);
        for (i, s) in out[start..].iter_mut().enumerate() {
            *s *= 0.5 + 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
        }
    }
    let rms = (out.iter().map(|s| s * s).sum::<f32>() / out.len().max(1) as f32).sqrt();
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if rms > 0.0 {
        let gain = (TARGET_RMS / rms).min(MAX_PEAK / peak);
        out.iter_mut().for_each(|s| *s *= gain);
    }
    out
}

/// The sample where `pcm` at [`RATE`] starts to be heard ([`HEARD_FROM`]),
/// [`LEAD_KEPT`] before it, and no later than [`MAX_LEAD`]; 0 for silence.
fn heard_from(pcm: &[f32]) -> usize {
    let peak = pcm.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let first = pcm.iter().position(|s| s.abs() >= peak * HEARD_FROM && peak > 0.0).unwrap_or(0);
    first.saturating_sub((LEAD_KEPT * RATE as f32) as usize).min((MAX_LEAD * RATE as f32) as usize)
}

/// `pcm` from `from` to `to` samples a second, by straight lines between
/// samples: enough for a whoosh, and cheap.
fn resample(pcm: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || pcm.is_empty() {
        return pcm.to_vec();
    }
    let step = from as f64 / to as f64;
    let n = ((pcm.len() as f64) / step) as usize;
    (0..n)
        .map(|i| {
            let at = i as f64 * step;
            let (j, t) = (at as usize, (at.fract()) as f32);
            let a = pcm[j.min(pcm.len() - 1)];
            let b = pcm[(j + 1).min(pcm.len() - 1)];
            a + (b - a) * t
        })
        .collect()
}

/// `secs` of a 440 Hz tone at half scale, 16-bit stereo at 44.1 kHz,
/// written to `path` as WAV: a library file for tests.
#[cfg(test)]
pub(crate) fn wav_for_tests(path: &Path, secs: f32) {
    wav_at_for_tests(path, secs, 44_100);
}

/// The same tone with `rate` written in its header, whatever it is: a
/// broken or hand-made file.
#[cfg(test)]
pub(crate) fn wav_at_for_tests(path: &Path, secs: f32, rate: u32) {
    let n = (44_100.0 * secs) as usize;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend(((36 + n * 4) as u32).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend(rate.wrapping_mul(4).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(((n * 4) as u32).to_le_bytes());
    for i in 0..n {
        let v = (16_000.0 * (i as f32 * 440.0 * std::f32::consts::TAU / 44_100.0).sin()) as i16;
        b.extend(v.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| amp * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin()).collect()
    }

    fn rms(p: &[f32]) -> f32 {
        (p.iter().map(|s| s * s).sum::<f32>() / p.len() as f32).sqrt()
    }

    #[test]
    fn a_quiet_file_and_a_loud_one_come_out_alike() {
        let (quiet, loud) = (shape(&sine(44_100, 2.0, 0.01), 44_100, 0.9, true), shape(&sine(48_000, 2.0, 0.9), 48_000, 0.9, true));
        assert_eq!(quiet.len(), (0.9 * RATE as f32) as usize, "cut to its length, at the speaker's rate");
        assert_eq!(quiet.len(), loud.len());
        let (a, b) = (rms(&quiet), rms(&loud));
        assert!((a / b - 1.0).abs() < 0.05, "{a} vs {b}");
        assert!(quiet.iter().chain(&loud).all(|s| s.abs() <= MAX_PEAK + 1e-4));
    }

    #[test]
    fn a_hit_keeps_its_peak_under_the_clicks() {
        let mut hit = vec![0.0; 48_000];
        hit[100] = 1.0;
        let out = shape(&hit, 48_000, 0.9, true);
        assert!(out.iter().fold(0.0f32, |m, s| m.max(s.abs())) <= MAX_PEAK + 1e-6);
    }

    #[test]
    fn a_cut_sound_fades_out_and_a_whole_one_is_left_as_it_ends() {
        let cut = shape(&sine(48_000, 2.0, 0.5), 48_000, 0.5, true);
        assert!(cut.last().unwrap().abs() < 1e-3, "faded to nothing");
        let sharp = shape(&sine(48_000, 2.0, 0.5), 48_000, 0.5, false);
        assert!(sharp[sharp.len() - 200..].iter().any(|s| s.abs() > TARGET_RMS), "no fade asked");
        let whole = shape(&sine(48_000, 0.3, 0.5), 48_000, 0.9, true);
        assert_eq!(whole.len(), (0.3 * RATE as f32) as usize, "a shorter file plays whole");
        assert!(whole[whole.len() - 200..].iter().any(|s| s.abs() > TARGET_RMS), "and is not faded: it ends on its own");
    }

    #[test]
    fn a_pause_at_the_start_is_not_played() {
        let mut late = vec![0.0; 14_400];
        late.extend(sine(48_000, 1.0, 0.5));
        let out = shape(&late, 48_000, 0.9, true);
        assert_eq!(out.len(), (0.9 * RATE as f32) as usize, "as long as asked, from the sound on");
        assert!(out[..480].iter().any(|s| s.abs() > TARGET_RMS * 0.5), "300 ms of silence, and heard within 10 ms");
        assert!(out[0].abs() < 1e-3, "and without a click");
    }

    #[test]
    fn what_starts_at_once_loses_nothing_and_a_barely_audible_lead_is_a_pause_too() {
        let now = sine(48_000, 1.0, 0.5);
        assert_eq!(heard_from(&now), 0);
        let mut faint = sine(48_000, 0.4, 0.001);
        let n = faint.len();
        faint.extend(sine(48_000, 0.5, 0.5));
        assert!(heard_from(&faint).abs_diff(n) <= 240, "-54 dB is not heard yet: {}", heard_from(&faint));
    }

    #[test]
    fn a_lead_of_many_seconds_gives_up_at_the_limit() {
        let mut long = vec![0.0; 48_000 * 5];
        long.extend(sine(48_000, 1.0, 0.5));
        assert_eq!(heard_from(&long), (MAX_LEAD * RATE as f32) as usize);
    }

    #[test]
    fn silence_stays_silence() {
        assert!(shape(&[0.0; 4800], 48_000, 0.9, true).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn resampling_keeps_the_length_in_time() {
        assert_eq!(resample(&[0.0; 44_100], 44_100, 48_000).len(), 48_000);
        assert_eq!(resample(&[1.0, 3.0], 1, 2), vec![1.0, 2.0, 3.0, 3.0]);
    }

    #[test]
    fn a_file_that_is_no_sound_says_so() {
        let p = std::env::temp_dir().join(format!("nova-not-a-sound-{}.mp3", std::process::id()));
        std::fs::write(&p, b"hello").unwrap();
        assert!(decode(&Clip::new(p.clone(), 0.9, true)).is_err());
        assert!(probe_secs(&p).is_none());
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn a_wav_file_is_read() {
        let p = std::env::temp_dir().join(format!("nova-tone-{}.wav", std::process::id()));
        wav_for_tests(&p, 1.0);
        assert!((probe_secs(&p).unwrap() - 1.0).abs() < 0.01);
        let pcm = decode(&Clip::new(p.clone(), 0.5, true)).unwrap();
        assert_eq!(pcm.len(), RATE as usize / 2);
        assert!((rms(&pcm) / TARGET_RMS - 1.0).abs() < 0.1, "{}", rms(&pcm));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn a_file_whose_rate_cannot_be_played_says_so_and_does_not_panic() {
        // 0 a second divided by nothing (#2792); 1 a second would be
        // resampled into ~400 million samples; 4 GHz would reserve tens of
        // gigabytes before reading a packet.
        for rate in [0, 1, 4_000_000_000] {
            let p = std::env::temp_dir().join(format!("nova-rate-{rate}-{}.wav", std::process::id()));
            wav_at_for_tests(&p, 0.2, rate);
            let got = std::panic::catch_unwind(|| decode(&Clip::new(p.clone(), 0.9, true)).is_err());
            let secs = std::panic::catch_unwind(|| probe_secs(&p));
            std::fs::remove_file(&p).unwrap();
            assert!(matches!(got, Ok(true)), "rate {rate}: an error, not a sound or a panic: {got:?}");
            assert!(matches!(secs, Ok(None)), "rate {rate}: no length either: {secs:?}");
        }
    }
}
