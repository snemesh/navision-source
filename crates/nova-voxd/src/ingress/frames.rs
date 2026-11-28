// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's frames in order ([`nova_voice::audio`]): which frame comes
//! next, which one comes after a gap (the phrase being heard ends there, its
//! sound is never spliced to what follows) and which one is late (dropped),
//! and whether a frame is one the contract allows. Pure: no clock, no I/O.

use nova_voice::audio::FRAME_BYTES;

/// What a client sends a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ingress {
    /// Frame `seq` of its sound: whole s16le samples at 16 kHz.
    Audio { seq: u64, pcm: Vec<u8> },
    /// Sound before frame `seq` was lost.
    Gap { seq: u64 },
}

/// Where a frame stands against those before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Right after the last one (or the first).
    Next,
    /// After frames that never came: the phrase ends before it.
    AfterGap,
    /// Not after the last one taken (a repeat, or late): dropped.
    Late,
}

/// The numbering of a session's frames.
#[derive(Debug, Default)]
pub struct Order {
    /// The last frame taken, or the one before a gap's `seq`.
    last: Option<u64>,
}

impl Order {
    /// Frame `seq` came.
    pub fn audio(&mut self, seq: u64) -> Place {
        let place = match self.last {
            None => Place::Next,
            Some(last) if seq == last.saturating_add(1) => Place::Next,
            Some(last) if seq > last => Place::AfterGap,
            Some(_) => return Place::Late,
        };
        self.last = Some(seq);
        place
    }

    /// The client said sound before `seq` was lost: the next frame is
    /// `seq` (or later); earlier ones are late from now on.
    pub fn gap(&mut self, seq: u64) {
        if let Some(before) = seq.checked_sub(1) {
            self.last = Some(self.last.map_or(before, |last| last.max(before)));
        }
    }
}

/// A frame the contract allows: some sound, whole samples, at most 20 ms;
/// else what is wrong with it, for the client's journal.
pub fn check(pcm: &[u8]) -> Result<(), String> {
    if pcm.is_empty() || !pcm.len().is_multiple_of(2) || pcm.len() > FRAME_BYTES {
        return Err(format!("Кадр звука не по договору: {} байт, а нужно целое число сэмплов, не больше {FRAME_BYTES}", pcm.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_in_a_row_skipped_and_late() {
        let mut order = Order::default();
        assert_eq!(order.audio(5), Place::Next, "the first frame may have any number");
        assert_eq!(order.audio(6), Place::Next);
        assert_eq!(order.audio(9), Place::AfterGap, "7 and 8 never came");
        assert_eq!(order.audio(10), Place::Next);
        assert_eq!(order.audio(10), Place::Late, "a repeat");
        assert_eq!(order.audio(8), Place::Late, "after its gap was closed");
        assert_eq!(order.audio(11), Place::Next, "a late frame does not move the order");
    }

    #[test]
    fn a_gap_said_moves_the_order_on() {
        let mut order = Order::default();
        order.audio(0);
        order.gap(4);
        assert_eq!(order.audio(4), Place::Next, "the sound goes on from the gap's seq");
        order.gap(2);
        assert_eq!(order.audio(5), Place::Next, "an older gap does not move it back");
        order.gap(9);
        assert_eq!(order.audio(7), Place::Late);
        let mut fresh = Order::default();
        fresh.gap(0);
        assert_eq!(fresh.audio(0), Place::Next);
    }

    #[test]
    fn a_frame_is_whole_samples_of_at_most_20_ms() {
        assert!(check(&[0; FRAME_BYTES]).is_ok());
        assert!(check(&[0; 2]).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[0; 3]).is_err());
        assert!(check(&[0; FRAME_BYTES + 2]).is_err());
    }
}
