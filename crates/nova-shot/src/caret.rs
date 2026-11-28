// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the caret can stand in a text mark: byte indexes of the text
//! between its letters and their x, as the letters are laid out; the
//! lines they make for `nova_edit`'s motions, and where a click puts the
//! caret.

use nova_edit::Lines;

/// Where the caret can stand on each line of a text: (byte index in the
/// whole text, x from the text's left), left to right. Laid out by
/// [`Fonts::stops`](crate::Fonts::stops).
#[derive(Debug, Clone, PartialEq)]
pub struct Stops(pub Vec<Vec<(usize, f32)>>);

impl Stops {
    /// The line `at` stands on.
    pub fn line(&self, at: usize) -> usize {
        self.0.iter().rposition(|l| l.first().is_some_and(|s| s.0 <= at)).unwrap_or(0)
    }

    /// The caret at `at`: its line and x.
    pub fn place(&self, at: usize) -> (usize, f32) {
        let line = self.line(at);
        let x = self.0.get(line).and_then(|l| l.iter().rev().find(|s| s.0 <= at)).map_or(0.0, |s| s.1);
        (line, x)
    }

    /// The stop of `line` nearest to `x`.
    pub fn nearest(&self, line: usize, x: f32) -> usize {
        let Some(stops) = self.0.get(line.min(self.0.len().saturating_sub(1))) else { return 0 };
        stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |s| s.0)
    }

    /// A click at `(x, y)` from the text's top left, lines `line_h` apart.
    pub fn hit(&self, (x, y): (f32, f32), line_h: f32) -> usize {
        let line = (y / line_h.max(1.0)).floor().max(0.0) as usize;
        self.nearest(line.min(self.0.len().saturating_sub(1)), x)
    }

    /// The lines for the keys: each from its first stop to its last (a
    /// text mark wraps only at its own line breaks).
    pub fn lines(&self) -> Lines {
        let ranges = self.0.iter().map(|l| l.first().map_or(0, |s| s.0)..l.last().map_or(0, |s| s.0)).collect();
        Lines::new(ranges, self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::Layout;

    /// Every letter 10 wide.
    fn stops(text: &str) -> Stops {
        let mut start = 0;
        Stops(
            text.split('\n')
                .map(|line| {
                    let out = nova_edit::grapheme::boundaries(line).enumerate().map(|(n, i)| (start + i, n as f32 * 10.0)).collect();
                    start += line.len() + 1;
                    out
                })
                .collect(),
        )
    }

    #[test]
    fn clicks_land_on_the_nearest_place() {
        let text = "кнопка  уехала вправо";
        let s = stops(text);
        // A click nearer the right of «к» than its left.
        assert_eq!(s.hit((7.0, 3.0), 20.0), "к".len());
        assert_eq!(s.hit((900.0, 3.0), 20.0), text.len(), "past the end: the end");
        let two = stops("ab\ncd");
        assert_eq!(two.hit((11.0, 25.0), 20.0), 4, "the second line");
        assert_eq!(two.hit((0.0, 500.0), 20.0), 3, "below: the last line");
        assert_eq!(two.place(3), (1, 0.0));
    }

    #[test]
    fn the_lines_for_the_keys() {
        let lines = stops("Тут\nошибка").lines();
        assert_eq!(lines.lines(), [0.."Тут".len(), "Тут\n".len().."Тут\nошибка".len()]);
        assert_eq!(lines.x(1, "Тут\nош".len()), 20.0);
        assert_eq!(lines.at(0, 14.0), "Т".len());
    }
}
