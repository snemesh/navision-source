// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The server's sound in the Mac's speakers (T5): the default output device
//! through cpal, fed from the [`Jitter`] ring.
//!
//! Stereo at the rate the device plays now when it can ([`choose`]): the
//! client names that rate in Hello and the server sends it (PipeWire
//! resamples there), so there is no resampling here. Another rate would make
//! cpal switch the device for every program on the Mac while the stream
//! lives.
//!
//! The device's callback only pulls from the ring: no allocation, no logs.
//! What it has to say — cpal's errors, the ring's counters — is told on the
//! network's thread, in [`Output::take`].

use super::jitter::{self, Feed, Jitter};
use super::Hear;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, Stream, StreamConfig, SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange};
use nova_remote_protocol::audio::Format;
use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

/// The rate taken when the device has it: the server's own, nothing to
/// resample there.
const RATE: u32 = 48_000;

/// The only layout played: the server's.
const CHANNELS: u16 = 2;

/// The rates the server sends: a device's current one outside them is not
/// kept.
const SERVED: RangeInclusive<u32> = 8_000..=192_000;

/// How often the counters are told.
const EVERY: Duration = Duration::from_secs(5);

/// The default device, playing what comes.
pub struct Output {
    feed: Feed,
    /// Plays while it lives; `Send` in cpal ≥ 0.17, so it stays here.
    _stream: Stream,
    /// cpal's errors, from its threads; a bounded channel, so sending
    /// allocates nothing.
    errors: Receiver<cpal::Error>,
    /// What the device plays, named in Hello.
    format: Format,
    /// Samples trimmed in [`EVERY`] above which the network is said to lag:
    /// 0.5 s of sound in 5 s, at the device's rate.
    lagging: u64,
    told: Instant,
    /// The device was said not to take the sound: once is enough.
    stuck: bool,
    underruns: u64,
    rejected: u64,
    trimmed: u64,
}

/// Which of `ranges` a stream is built from, and at what rate: the device's
/// `current` configuration when it is stereo f32 or i16 at a rate the server
/// sends and one of `ranges` has it, so the device is not switched; else
/// stereo f32 or i16 at the rate nearest to 48 kHz, f32 before i16. `None`:
/// nothing stereo in f32 or i16.
pub fn choose(current: Option<&SupportedStreamConfig>, ranges: &[SupportedStreamConfigRange]) -> Option<(usize, u32)> {
    let plays = |channels: u16, format: SampleFormat| channels == CHANNELS && matches!(format, SampleFormat::F32 | SampleFormat::I16);
    let kept = current.filter(|c| plays(c.channels(), c.sample_format()) && SERVED.contains(&c.sample_rate())).and_then(|c| {
        let rate = c.sample_rate();
        ranges
            .iter()
            .position(|r| r.channels() == c.channels() && r.sample_format() == c.sample_format() && (r.min_sample_rate()..=r.max_sample_rate()).contains(&rate))
            .map(|i| (i, rate))
    });
    kept.or_else(|| {
        ranges
            .iter()
            .enumerate()
            .filter(|(_, r)| plays(r.channels(), r.sample_format()))
            .map(|(i, r)| (i, RATE.clamp(r.min_sample_rate(), r.max_sample_rate())))
            .min_by_key(|&(i, rate)| (rate.abs_diff(RATE), ranges[i].sample_format() != SampleFormat::F32))
    })
}

/// What changed about the device in one [`EVERY`].
#[derive(Debug, PartialEq, Eq)]
enum Device {
    Same,
    /// It stopped taking the sound: something was rejected.
    Stuck,
    /// It was stuck and takes the sound again: nothing rejected.
    PlaysAgain,
}

/// What one [`EVERY`] is told about, from what went in it: (the network
/// lags — more than `lagging` trimmed; how the device changed, `stuck`
/// being what it was before).
fn warnings(trimmed: u64, rejected: u64, lagging: u64, stuck: bool) -> (bool, Device) {
    let device = match (stuck, rejected > 0) {
        (false, true) => Device::Stuck,
        (true, false) => Device::PlaysAgain,
        _ => Device::Same,
    };
    (trimmed > lagging, device)
}

impl Output {
    /// The default device in stereo, f32 or i16, as [`choose`] picks (a KEF
    /// Coda has only 44.1 kHz); playing — silence until sound comes. `Err`
    /// says why there will be no sound.
    pub fn open() -> Result<Output, String> {
        let device = cpal::default_host().default_output_device().ok_or("no output device")?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|err| format!("? ({err})"));
        let ranges = device.supported_output_configs().map_err(|err| format!("{name}: configs not read: {err}"))?;
        let ranges: Vec<_> = ranges.collect();
        let current = device
            .default_output_config()
            .inspect_err(|err| tracing::debug!(device = %name, %err, "remote: the device's current config not read"))
            .ok();
        let (i, rate) = choose(current.as_ref(), &ranges).ok_or_else(|| {
            let has: Vec<_> =
                ranges.iter().map(|r| format!("{}ch {}-{} Hz {}", r.channels(), r.min_sample_rate(), r.max_sample_rate(), r.sample_format())).collect();
            format!("{name}: no stereo f32 or i16, has [{}]", has.join(", "))
        })?;
        let range = &ranges[i];
        let format = range.sample_format();
        // 10 ms at a time, well under the ring's 40 ms gathering, or every
        // callback would find the ring short.
        let ten_ms = rate / 100;
        let frames = match *range.buffer_size() {
            SupportedBufferSize::Range { min, max } => ten_ms.clamp(min, max),
            SupportedBufferSize::Unknown => ten_ms,
        };
        if frames != ten_ms {
            tracing::debug!(frames, rate, "remote: sound buffer is not 10 ms");
        }
        let config = StreamConfig { channels: CHANNELS, sample_rate: rate, buffer_size: BufferSize::Fixed(frames) };

        let (feed, mut play) = Jitter::new(rate);
        let (tx, errors) = mpsc::sync_channel(8);
        let on_error = move |err| tell(&tx, err);
        let stream = match format {
            SampleFormat::F32 => device.build_output_stream(config, move |out: &mut [f32], _: &_| play.pull_f32(out), on_error, None),
            _ => device.build_output_stream(config, move |out: &mut [i16], _: &_| play.pull(out), on_error, None),
        }
        .map_err(|err| format!("{name}: stream not built: {err}"))?;
        stream.play().map_err(|err| format!("{name}: stream not started: {err}"))?;
        tracing::info!(device = %name, rate, channels = CHANNELS, sample = %format, frames, "remote: sound plays");
        let format = Format::Pcm16 { rate, channels: CHANNELS as u8 };
        let lagging = jitter::cap(rate) as u64;
        Ok(Output { feed, _stream: stream, errors, format, lagging, told: Instant::now(), stuck: false, underruns: 0, rejected: 0, trimmed: 0 })
    }

    /// What the device plays: s16 stereo at its rate, to name in Hello.
    pub fn format(&self) -> Format {
        self.format
    }

    #[cfg(test)]
    fn stats(&self) -> &super::jitter::Stats {
        self.feed.stats()
    }

    /// cpal's errors and, once in [`EVERY`], the counters.
    fn report(&mut self) {
        while let Ok(err) = self.errors.try_recv() {
            tracing::warn!(%err, kind = ?err.kind(), "remote: sound device");
        }
        if self.told.elapsed() < EVERY {
            return;
        }
        self.told = Instant::now();
        let stats = self.feed.stats();
        let (underruns, rejected, trimmed) = (stats.underruns(), stats.rejected(), stats.trimmed());
        let (short, refused, old) = (underruns - self.underruns, rejected - self.rejected, trimmed - self.trimmed);
        (self.underruns, self.rejected, self.trimmed) = (underruns, rejected, trimmed);
        tracing::debug!(underruns = short, rejected = refused, trimmed = old, "remote: sound in the last 5 s");
        let (lags, device) = warnings(old, refused, self.lagging, self.stuck);
        if lags {
            tracing::warn!(trimmed = old, "remote: the network is not keeping up with the sound");
        }
        match device {
            Device::Stuck => {
                self.stuck = true;
                tracing::warn!(rejected = refused, "remote: the sound device is not taking the sound");
            }
            Device::PlaysAgain => {
                self.stuck = false;
                tracing::info!("remote: the sound device plays again");
            }
            Device::Same => {}
        }
    }
}

/// From cpal's thread: a full channel loses the error, the ones before it
/// are told.
fn tell(tx: &SyncSender<cpal::Error>, err: cpal::Error) {
    let _lost_when_full = tx.try_send(err);
}

impl Hear for Output {
    fn take(&mut self, _seq: u64, pcm: &[u8]) {
        self.feed.push(pcm);
        self.report();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand on a Mac with a device:
    /// `cargo test -p nova-remote-app --lib -- --ignored output_keeps_up_with_the_sound`.
    /// Silence, not a tone: nothing is heard from the speakers.
    ///
    /// 2 s of 20 ms chunks at the device's rate, chunk `n` at `start + n × 20
    /// ms` (a schedule, not sleeps one after another: those add up and would
    /// make underruns of their own). After 0.3 s of warming up the device
    /// takes every chunk: no underrun, nothing trimmed or rejected. 2 s is
    /// four times the ring, so a device that does not take the sound at all
    /// fails here too (rejected). Then the chunks stop and underruns grow:
    /// the callback really runs.
    #[test]
    #[ignore]
    fn output_keeps_up_with_the_sound() {
        let mut out = Output::open().expect("output opens");
        let Format::Pcm16 { rate, channels } = out.format();
        assert_eq!(channels, 2);
        // 20 ms: rate / 50 frames of 2 channels × 2 bytes.
        let chunk = vec![0u8; (rate / 50) as usize * 4];
        let (step, chunks, warm) = (Duration::from_millis(20), 100u32, 15u32);
        let start = Instant::now();
        let mut after_warming = None;
        for n in 0..chunks {
            if let Some(wait) = (start + step * n).checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            if n == warm {
                let s = out.stats();
                after_warming = Some((s.underruns(), s.trimmed(), s.rejected()));
            }
            out.take(n as u64, &chunk);
        }
        let late = start.elapsed().saturating_sub(step * (chunks - 1));
        assert!(late < Duration::from_millis(20), "the test itself fell behind its schedule by {late:?}");
        // The last chunk plays out (40 ms or so in the ring).
        std::thread::sleep(Duration::from_millis(15));
        let (underruns, trimmed, rejected) = after_warming.unwrap();
        let s = out.stats();
        let (u, t, r) = (s.underruns() - underruns, s.trimmed() - trimmed, s.rejected() - rejected);
        eprintln!("rate {rate}; after warming: underruns {u}, trimmed {t}, rejected {r}; in all: underruns {}, dropped {}", s.underruns(), s.dropped());
        assert_eq!(u, 0, "underruns after warming up: the device was short of sound");
        assert_eq!(t, 0, "samples trimmed after warming up: more than 80 ms piled up");
        assert_eq!(r, 0, "samples rejected after warming up: the device is not taking the sound");

        // No more chunks: the ring runs dry while playing.
        let before = out.stats().underruns();
        std::thread::sleep(Duration::from_millis(200));
        assert!(out.stats().underruns() > before, "no underrun once the chunks stopped: the device's callback does not run");
    }

    // T11 (1): which configuration `Output::open` takes, as a function of what
    // the device reports, so the choice is checked with no device:
    // `pub fn choose(current: Option<&SupportedStreamConfig>, ranges:
    // &[SupportedStreamConfigRange]) -> Option<(usize, u32)>` — the index in
    // `ranges` and the rate. `current` is `default_output_config()` (`None`
    // when it failed). The device's current configuration wins when it is
    // stereo f32 or i16 at 8000..=192000 Hz and one of `ranges` has it (same
    // channels and format, the rate within): the device's rate is not
    // switched for the other programs on the Mac. Otherwise the earlier rule:
    // stereo f32 or i16, the rate nearest to 48 kHz, f32 before i16.

    use cpal::{SupportedStreamConfig, SupportedStreamConfigRange};

    fn range(channels: u16, min: u32, max: u32, format: SampleFormat) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(channels, min, max, SupportedBufferSize::Range { min: 64, max: 4096 }, format)
    }

    fn current(channels: u16, rate: u32, format: SampleFormat) -> SupportedStreamConfig {
        SupportedStreamConfig::new(channels, rate, SupportedBufferSize::Range { min: 64, max: 4096 }, format)
    }

    /// A Mac's built-in speakers: stereo f32 and i16 at 44.1 and 48 kHz.
    fn speakers() -> Vec<SupportedStreamConfigRange> {
        vec![
            range(2, 44_100, 44_100, SampleFormat::F32),
            range(2, 48_000, 48_000, SampleFormat::F32),
            range(2, 44_100, 44_100, SampleFormat::I16),
            range(2, 48_000, 48_000, SampleFormat::I16),
        ]
    }

    #[test]
    fn choose_keeps_the_device_at_its_current_44_1_khz() {
        let ranges = speakers();
        let now = current(2, 44_100, SampleFormat::F32);
        assert_eq!(choose(Some(&now), &ranges), Some((0, 44_100)), "48 kHz is there, but the device is not switched");
    }

    #[test]
    fn choose_keeps_the_current_i16_format_too() {
        let ranges = speakers();
        let now = current(2, 44_100, SampleFormat::I16);
        assert_eq!(choose(Some(&now), &ranges), Some((2, 44_100)), "the range of the current format, not the f32 one");
    }

    #[test]
    fn choose_takes_the_current_rate_inside_a_wide_range() {
        let ranges = vec![range(2, 8_000, 192_000, SampleFormat::F32)];
        let now = current(2, 96_000, SampleFormat::F32);
        assert_eq!(choose(Some(&now), &ranges), Some((0, 96_000)));
    }

    #[test]
    fn choose_without_a_current_config_takes_the_nearest_to_48_khz() {
        assert_eq!(choose(None, &speakers()), Some((1, 48_000)), "f32 at 48 kHz, as before");
    }

    #[test]
    fn choose_passes_over_a_current_config_in_mono() {
        let now = current(1, 44_100, SampleFormat::F32);
        assert_eq!(choose(Some(&now), &speakers()), Some((1, 48_000)));
    }

    #[test]
    fn choose_passes_over_a_current_format_it_does_not_play() {
        let mut ranges = speakers();
        ranges.push(range(2, 44_100, 44_100, SampleFormat::I32));
        let now = current(2, 44_100, SampleFormat::I32);
        assert_eq!(choose(Some(&now), &ranges), Some((1, 48_000)), "only f32 and i16 are played");
    }

    #[test]
    fn choose_passes_over_a_current_rate_the_server_does_not_send() {
        let ranges = vec![range(2, 8_000, 384_000, SampleFormat::F32)];
        let now = current(2, 384_000, SampleFormat::F32);
        assert_eq!(choose(Some(&now), &ranges), Some((0, 48_000)), "above 192 kHz: the nearest to 48 kHz instead");
    }

    #[test]
    fn choose_passes_over_a_current_config_no_range_has() {
        // What the device says it plays now and what it lists disagree:
        // the list is what a stream is built from.
        let ranges = vec![range(2, 48_000, 48_000, SampleFormat::F32)];
        let now = current(2, 44_100, SampleFormat::F32);
        assert_eq!(choose(Some(&now), &ranges), Some((0, 48_000)));
    }

    #[test]
    fn choose_takes_the_only_rate_a_device_has() {
        // A KEF Coda: 44.1 kHz only.
        let ranges = vec![range(2, 44_100, 44_100, SampleFormat::F32)];
        assert_eq!(choose(None, &ranges), Some((0, 44_100)));
        let mono = current(1, 48_000, SampleFormat::F32);
        assert_eq!(choose(Some(&mono), &ranges), Some((0, 44_100)));
    }

    #[test]
    fn choose_finds_nothing_with_no_stereo_f32_or_i16() {
        let ranges = vec![range(1, 48_000, 48_000, SampleFormat::F32), range(2, 48_000, 48_000, SampleFormat::I32)];
        assert_eq!(choose(None, &ranges), None);
        let now = current(2, 48_000, SampleFormat::I32);
        assert_eq!(choose(Some(&now), &ranges), None);
        assert_eq!(choose(None, &[]), None);
    }

    #[test]
    fn warnings_tell_the_network_only_by_what_was_trimmed() {
        let lagging = 48_000;
        assert_eq!(warnings(lagging + 1, 0, lagging, false), (true, Device::Same));
        assert_eq!(warnings(lagging, 0, lagging, false), (false, Device::Same), "up to the threshold is not lagging");
        // A device that is gone: every chunk is rejected, and none of it is
        // the network's.
        assert_eq!(warnings(0, 10 * lagging, lagging, false), (false, Device::Stuck));
    }

    #[test]
    fn warnings_tell_the_stuck_device_once_and_when_it_plays_again() {
        assert_eq!(warnings(0, 3_840, 48_000, true), (false, Device::Same), "told already");
        assert_eq!(warnings(0, 0, 48_000, false), (false, Device::Same));
        assert_eq!(warnings(0, 0, 48_000, true), (false, Device::PlaysAgain), "nothing rejected: it reads again");
    }
}
