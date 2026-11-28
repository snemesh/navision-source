// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screen as plain text, for the agent at the prompt (`nova-ctl term`):
//! wrapped lines joined, trailing blanks and empty lines dropped, as
//! `tmux capture-pane -J` gave it.

use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::{Column, Line},
    term::cell::{Cell, Flags},
};

pub fn text(grid: &Grid<Cell>, history: usize) -> String {
    let first = -(history.min(grid.history_size()) as i32);
    let last = grid.screen_lines() as i32;
    let mut out = String::new();
    for line in first..last {
        let row = &grid[Line(line)];
        let mut text = String::new();
        for col in 0..grid.columns() {
            let cell = &row[Column(col)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(cell.c);
            text.extend(cell.zerowidth().into_iter().flatten());
        }
        let wrapped = row[Column(grid.columns() - 1)].flags.contains(Flags::WRAPLINE);
        if wrapped {
            out.push_str(&text);
        } else {
            out.push_str(text.trim_end_matches(' '));
            out.push('\n');
        }
    }
    let end = out.trim_end_matches(['\n', ' ']).len();
    out.truncate(end);
    out
}

#[cfg(test)]
mod tests {
    use crate::screen::Screen;

    #[test]
    fn wrapped_lines_are_joined_and_the_end_is_trimmed() {
        let mut s = Screen::new(8, 6);
        s.feed(b"$ echo hi   \r\nhi\r\n0123456789\r\n");
        assert_eq!(s.text(0), "$ echo hi\nhi\n0123456789");
    }

    #[test]
    fn history_comes_from_above_the_screen() {
        let mut s = Screen::new(10, 2);
        s.feed(b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(s.text(0), "three\nfour");
        assert_eq!(s.text(1), "two\nthree\nfour");
        assert_eq!(s.text(99), "one\ntwo\nthree\nfour", "no more than there is");
    }

    #[test]
    fn wide_characters_count_once() {
        let mut s = Screen::new(10, 2);
        s.feed("ок 日本".as_bytes());
        assert_eq!(s.text(0), "ок 日本");
    }
}
