// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Why frames built the whole scene (`NOVA_PROFILE`): who marked the scene
//! changed — a commit, a ticker by its name, the pointer, or other events
//! (input, protocol requests, the control socket) — and why a kept scene
//! could not be brought up to date in place ([`crate::render::Refused`]).
//! A `full` count with `moving []` and `commits (scene 0)` names its cause
//! here, so a live line alone tells where to look.

use std::fmt;

/// Counts by cause, in the order the causes first came.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tally(Vec<(&'static str, u32)>);

impl Tally {
    pub fn add(&mut self, cause: &'static str) {
        match self.0.iter_mut().find(|(c, _)| *c == cause) {
            Some((_, n)) => *n += 1,
            None => self.0.push((cause, 1)),
        }
    }
}

impl fmt::Display for Tally {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (cause, n)) in self.0.iter().enumerate() {
            write!(f, "{}{cause} {n}", if i == 0 { "" } else { ", " })?;
        }
        Ok(())
    }
}

/// The causes of one period.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Why {
    /// Passes of the loop in which something marked the scene changed,
    /// by the first that did.
    pub marked: Tally,
    /// Frames whose kept scene could not be brought up to date, by why.
    pub refused: Tally,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "scene marked by [{}], kept refused [{}]", self.marked, self.refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causes_are_counted_in_the_order_they_came() {
        let mut why = Why::default();
        for cause in ["agents", "events", "agents", "pointer"] {
            why.marked.add(cause);
        }
        why.refused.add("moved");
        assert_eq!(why.to_string(), "scene marked by [agents 2, events 1, pointer 1], kept refused [moved 1]");
        assert_eq!(Why::default().to_string(), "scene marked by [], kept refused []");
    }
}
