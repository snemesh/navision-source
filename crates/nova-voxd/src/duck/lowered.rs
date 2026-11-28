// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which streams of other programs NovaOS lowered, what each played at
//! before and what it was last set to: the pure part of ducking. Lowering
//! keeps a stream's own volume; giving it back touches only a stream still
//! at what NovaOS set — one the user changed meanwhile is theirs and stays
//! as they left it. Changes go in steps along a cube-root curve, so the
//! fade sounds even (the same curve as the system's volume slider).
//!
//! The session manager remembers a volume per program (WirePlumber's
//! `stream-properties`). While others are lowered that memory is off
//! ([`super::Mixer::remember`]), so a lowered volume never becomes the
//! program's own (#1353). A new stream of a lowered program that starts
//! at the lowered volume all the same (a memory left from an older
//! service) is taken for the one it replaces ([`Stream::app`]): it is not
//! lowered twice, and it is what gets the program's own volume back.
//!
//! Every step of a fade is written down before the mixer is asked
//! ([`Lowered::toward`] keeps it as the stream's `pending` volume) and
//! confirmed after ([`Lowered::played`]): a service killed between the two
//! leaves the stream at one of them, and either is known as NovaOS's, so
//! the next one gives back the original, not where the fade stopped.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A playback stream of another program.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    /// Never reused while the session lives, unlike `id`.
    pub serial: u64,
    /// What to address it by now.
    pub id: u32,
    /// Its channels' volumes, linear.
    pub volumes: Vec<f32>,
    /// Whose volume it shares in the session manager's memory; empty: none.
    pub app: String,
}

/// A change of one stream, from where it is to where it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub serial: u64,
    pub id: u32,
    pub from: Vec<f32>,
    pub to: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    original: Vec<f32>,
    now: Vec<f32>,
    #[serde(default)]
    app: String,
    /// What to address the stream by (its `id` at the last listing).
    #[serde(default)]
    id: u32,
    /// The step being set: written before the mixer is asked, so a stream
    /// found there was set by NovaOS too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Vec<f32>>,
}

/// Volumes closer than this are the same (PipeWire keeps floats).
const CLOSE: f32 = 0.005;

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= CLOSE)
}

/// The lowered streams by serial; kept on disk while any are, so a crashed
/// service gives them back the next time it starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lowered(BTreeMap<u64, Kept>);

impl Lowered {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where each stream is now: at the step that was being set, that step
    /// landed; its id is the one it has now.
    fn settle(&mut self, streams: &[Stream]) {
        for (serial, k) in &mut self.0 {
            let Some(s) = streams.iter().find(|s| s.serial == *serial) else { continue };
            k.id = s.id;
            if let Some(p) = k.pending.take() {
                if same(&p, &s.volumes) {
                    k.now = p;
                }
            }
        }
    }

    /// A stream gone whose program has a new one at what was set: the new
    /// one is it.
    fn adopt(&mut self, streams: &[Stream]) {
        self.settle(streams);
        let gone: Vec<u64> = self.0.keys().copied().filter(|serial| !streams.iter().any(|s| s.serial == *serial)).collect();
        for serial in gone {
            let k = &self.0[&serial];
            let heir = streams.iter().find(|s| !k.app.is_empty() && s.app == k.app && !self.0.contains_key(&s.serial) && same(&k.now, &s.volumes));
            if let Some(heir) = heir {
                let (serial_now, id) = (heir.serial, heir.id);
                let mut kept = self.0.remove(&serial).expect("listed");
                kept.id = id;
                self.0.insert(serial_now, kept);
            }
        }
    }

    /// Every stream to `level` of its own volume; at 1 or more, back to it.
    pub fn lower(&mut self, level: f32, streams: &[Stream]) -> Vec<Move> {
        if level >= 1.0 {
            return self.restore(streams);
        }
        self.adopt(streams);
        self.0.retain(|serial, _| streams.iter().any(|s| s.serial == *serial));
        let mut moves = Vec::new();
        for s in streams {
            let original = match self.0.get(&s.serial) {
                Some(k) if same(&k.now, &s.volumes) => k.original.clone(),
                Some(_) => {
                    self.0.remove(&s.serial);
                    continue;
                }
                None => s.volumes.clone(),
            };
            let to: Vec<f32> = original.iter().map(|v| v * level).collect();
            self.0.insert(s.serial, Kept { original, now: s.volumes.clone(), app: s.app.clone(), id: s.id, pending: None });
            if !same(&to, &s.volumes) {
                moves.push(Move { serial: s.serial, id: s.id, from: s.volumes.clone(), to });
            }
        }
        moves
    }

    /// Every stream still at what was set back to its own volume. The ones
    /// gone or changed by the user are forgotten; the rest stay known until
    /// [`Lowered::clear`], so a fade cut short by new speech lowers them again.
    pub fn restore(&mut self, streams: &[Stream]) -> Vec<Move> {
        self.adopt(streams);
        let mut moves = Vec::new();
        self.0.retain(|serial, k| {
            let Some(s) = streams.iter().find(|s| s.serial == *serial) else { return false };
            if !same(&k.now, &s.volumes) {
                return false;
            }
            if !same(&k.original, &s.volumes) {
                moves.push(Move { serial: *serial, id: s.id, from: s.volumes.clone(), to: k.original.clone() });
            }
            true
        });
        moves
    }

    /// What stream `serial` was just set to.
    pub fn played(&mut self, serial: u64, volumes: &[f32]) {
        if let Some(k) = self.0.get_mut(&serial) {
            k.now = volumes.to_vec();
            k.pending = None;
        }
    }

    /// The next step of every stream known towards `level` of its own volume
    /// (1 or more: the volume itself), `left` steps before it is there
    /// (along the cube-root curve, so steps from wherever a stream is now
    /// make one even fade). Each is kept as pending until [`Lowered::played`].
    pub fn toward(&mut self, level: f32, left: usize) -> Vec<Move> {
        let level = level.min(1.0);
        let mut moves = Vec::new();
        for (serial, k) in &mut self.0 {
            let to: Vec<f32> = k.original.iter().map(|v| v * level).collect();
            if same(&to, &k.now) {
                continue;
            }
            let m = Move { serial: *serial, id: k.id, from: k.now.clone(), to };
            let next = step(&m, 1, left.max(1));
            k.pending = Some(next.clone());
            moves.push(Move { to: next, ..m });
        }
        moves
    }

    /// All given back.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Step `at` of `steps` (1-based) of `m`, along the cube-root curve.
pub fn step(m: &Move, at: usize, steps: usize) -> Vec<f32> {
    let t = at as f32 / steps.max(1) as f32;
    m.from.iter().zip(&m.to).map(|(a, b)| (a.cbrt() + (b.cbrt() - a.cbrt()) * t).powi(3)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(serial: u64, v: f32) -> Stream {
        Stream { serial, id: serial as u32 + 100, volumes: vec![v, v], app: format!("app:{serial}") }
    }

    /// Applies the moves, as the mixer would.
    fn apply(streams: &mut [Stream], lowered: &mut Lowered, moves: &[Move]) {
        for m in moves {
            let s = streams.iter_mut().find(|s| s.serial == m.serial).unwrap();
            s.volumes = m.to.clone();
            lowered.played(m.serial, &m.to);
        }
    }

    #[test]
    fn streams_go_down_to_a_share_of_their_own_and_come_back_to_it() {
        let mut streams = vec![stream(1, 1.0), stream(2, 0.5)];
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.2, &streams);
        assert_eq!(moves.iter().map(|m| (m.id, m.to[0])).collect::<Vec<_>>(), [(101, 0.2), (102, 0.1)]);
        apply(&mut streams, &mut lowered, &moves);
        // The next piece of speech: they stay where they are.
        assert!(lowered.lower(0.2, &streams).is_empty());
        let back = lowered.restore(&streams);
        assert_eq!(back.iter().map(|m| (m.serial, m.to[0])).collect::<Vec<_>>(), [(1, 1.0), (2, 0.5)]);
        apply(&mut streams, &mut lowered, &back);
        lowered.clear();
        assert!(lowered.is_empty());
    }

    #[test]
    fn a_stream_the_user_changed_meanwhile_is_left_as_they_set_it() {
        let mut streams = vec![stream(1, 0.8), stream(2, 0.8)];
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.5, &streams);
        apply(&mut streams, &mut lowered, &moves);
        streams[0].volumes = vec![0.9, 0.9];
        let back = lowered.restore(&streams);
        assert_eq!(back.iter().map(|m| m.serial).collect::<Vec<_>>(), [2], "only the untouched one comes back");
        // Lowering again also leaves it alone, and forgets a stream gone.
        let mut lowered = Lowered::default();
        let mut streams = vec![stream(1, 0.8), stream(2, 0.8)];
        let moves = lowered.lower(0.5, &streams);
        apply(&mut streams, &mut lowered, &moves);
        streams[0].volumes = vec![0.6, 0.6];
        streams.remove(1);
        assert!(lowered.lower(0.5, &streams).is_empty());
        assert!(lowered.is_empty());
    }

    #[test]
    fn a_new_stream_is_lowered_with_the_next_speech_and_another_level_applies_to_the_original() {
        let mut streams = vec![stream(1, 1.0)];
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.2, &streams);
        apply(&mut streams, &mut lowered, &moves);
        streams.push(stream(3, 0.6));
        let moves = lowered.lower(0.5, &streams);
        assert_eq!(moves.iter().map(|m| (m.serial, m.to[0])).collect::<Vec<_>>(), [(1, 0.5), (3, 0.3)]);
        apply(&mut streams, &mut lowered, &moves);
        // «Нет»: everything back, nothing new is touched.
        streams.push(stream(4, 0.7));
        let moves = lowered.lower(1.0, &streams);
        assert_eq!(moves.iter().map(|m| (m.serial, m.to[0])).collect::<Vec<_>>(), [(1, 1.0), (3, 0.6)]);
    }

    #[test]
    fn a_fade_cut_short_by_new_speech_lowers_from_where_it_got_to() {
        let mut streams = vec![stream(1, 1.0)];
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.2, &streams);
        apply(&mut streams, &mut lowered, &moves);
        let back = lowered.restore(&streams);
        let half = step(&back[0], 2, 4);
        streams[0].volumes = half.clone();
        lowered.played(1, &half);
        let again = lowered.lower(0.2, &streams);
        assert_eq!(again.len(), 1);
        assert!((again[0].to[0] - 0.2).abs() < 1e-6, "the original is still 1: {again:?}");
    }

    #[test]
    fn the_next_track_of_a_lowered_program_is_taken_for_the_one_it_replaces() {
        let mut streams = vec![stream(1, 0.8)];
        let mut lowered = Lowered::default();
        let moves = lowered.lower(0.25, &streams);
        apply(&mut streams, &mut lowered, &moves);
        // The track ends; the session manager starts the next one where the program was left.
        streams = vec![Stream { serial: 2, id: 120, volumes: vec![0.2, 0.2], app: "app:1".into() }];
        assert!(lowered.lower(0.25, &streams).is_empty(), "not lowered twice");
        let back = lowered.restore(&streams);
        assert_eq!(back.iter().map(|m| (m.id, m.to[0])).collect::<Vec<_>>(), [(120, 0.8)], "the program's own volume comes back");
        // A stream of another program at that level is not taken.
        let mut lowered = Lowered::default();
        let mut streams = vec![stream(1, 0.8)];
        let moves = lowered.lower(0.25, &streams);
        apply(&mut streams, &mut lowered, &moves);
        streams = vec![Stream { serial: 3, id: 130, volumes: vec![0.2, 0.2], app: "app:other".into() }];
        assert!(lowered.restore(&streams).is_empty());
    }

    #[test]
    fn steps_follow_the_cube_root_curve_and_end_exactly() {
        let m = Move { serial: 1, id: 1, from: vec![1.0], to: vec![0.125] };
        assert_eq!(step(&m, 4, 4), [0.125]);
        assert!((step(&m, 2, 4)[0] - 0.75f32.powi(3)).abs() < 1e-6);
        assert!(step(&m, 1, 4)[0] < 1.0 && step(&m, 1, 4)[0] > step(&m, 3, 4)[0]);
    }

    #[test]
    fn steps_written_down_before_they_land_are_known_after_a_kill() {
        let mut streams = vec![stream(1, 1.0)];
        let mut lowered = Lowered::default();
        lowered.lower(0.2, &streams);
        // The first of four steps is set, the service killed before it is confirmed.
        let first = lowered.toward(0.2, 4);
        streams[0].volumes = first[0].to.clone();
        let text = serde_json::to_vec(&lowered).unwrap();
        let mut next: Lowered = serde_json::from_slice(&text).unwrap();
        let back = next.restore(&streams);
        assert_eq!(back.iter().map(|m| m.to[0]).collect::<Vec<_>>(), [1.0], "the original, not where it stopped");
        // A step that never landed: the stream is still at the confirmed one.
        let mut streams = vec![stream(1, 1.0)];
        let mut lowered = Lowered::default();
        lowered.lower(0.2, &streams);
        let first = lowered.toward(0.2, 4);
        lowered.played(1, &first[0].to);
        streams[0].volumes = first[0].to.clone();
        lowered.toward(0.2, 3);
        assert_eq!(lowered.restore(&streams).len(), 1, "still NovaOS's");
    }

    #[test]
    fn steps_toward_a_level_end_there_from_wherever_the_fade_is() {
        let streams = vec![stream(1, 1.0)];
        let mut lowered = Lowered::default();
        lowered.lower(0.2, &streams);
        for left in (1..=3).rev() {
            let moves = lowered.toward(0.2, left);
            lowered.played(1, &moves[0].to);
        }
        assert!(lowered.toward(0.2, 1).is_empty(), "there");
        // Back up from part way.
        let up = lowered.toward(1.0, 2);
        assert!(up[0].to[0] > 0.2 && up[0].to[0] < 1.0);
        lowered.played(1, &up[0].to);
        let last = lowered.toward(1.0, 1);
        assert!((last[0].to[0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn what_is_lowered_survives_a_round_trip_through_its_file() {
        let streams = vec![stream(7, 0.9)];
        let mut lowered = Lowered::default();
        lowered.lower(0.2, &streams);
        let text = serde_json::to_string(&lowered).unwrap();
        assert_eq!(serde_json::from_str::<Lowered>(&text).unwrap(), lowered);
    }
}
