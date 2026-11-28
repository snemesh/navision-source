// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The framing of the protocol: one JSON value per line, and how long a line may be.

use serde::Serialize;

/// Longest request line the compositor reads; a longer one drops the client.
pub const MAX_LINE: usize = 64 * 1024;

/// One protocol line: `value` as JSON and a newline.
pub fn to_line(value: &impl Serialize) -> Vec<u8> {
    // Protocol types have no maps with non-string keys: this cannot fail.
    let mut line = serde_json::to_vec(value).unwrap_or_default();
    line.push(b'\n');
    line
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde::de::DeserializeOwned;

    pub(crate) fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
        let line = to_line(&value);
        assert_eq!(line.last(), Some(&b'\n'));
        assert_eq!(line.iter().filter(|b| **b == b'\n').count(), 1, "one object per line");
        let back: T = serde_json::from_slice(&line).unwrap();
        assert_eq!(back, value);
    }
}
