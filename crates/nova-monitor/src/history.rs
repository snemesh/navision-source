// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The last N values of something, for a chart: a ring that drops the
//! oldest, so a window that stays open for days keeps the same memory.

use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq)]
pub struct History {
    cap: usize,
    values: VecDeque<f32>,
}

impl History {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), values: VecDeque::with_capacity(cap.max(1)) }
    }

    pub fn push(&mut self, v: f32) {
        if self.values.len() == self.cap {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    pub fn last(&self) -> Option<f32> {
        self.values.back().copied()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Oldest first.
    pub fn values(&self) -> impl Iterator<Item = f32> + '_ {
        self.values.iter().copied()
    }

    pub fn max(&self) -> f32 {
        self.values.iter().copied().fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_cap_values() {
        let mut h = History::new(3);
        for v in [1.0, 2.0, 3.0, 4.0] {
            h.push(v);
        }
        assert_eq!(h.values().collect::<Vec<_>>(), [2.0, 3.0, 4.0]);
        assert_eq!((h.last(), h.max(), h.len()), (Some(4.0), 4.0, 3));
    }
}
