// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Physical key neighbours on QWERTY and ЙЦУКЕН, for realistic typos.

const ROWS: [&[&str]; 2] = [
    &["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"],
    &["1234567890", "йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"],
];

/// Keys next to `c` on the same layout (same row and the rows above and below),
/// of the same kind (letter or digit) and case. Empty for characters not on these layouts.
pub(crate) fn neighbours(c: char) -> Vec<char> {
    let lower = c.to_lowercase().next().unwrap_or(c);
    let upper = c != lower;
    let mut out = Vec::new();
    for rows in ROWS {
        let rows: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let Some((r, i)) = rows
            .iter()
            .enumerate()
            .find_map(|(r, row)| row.iter().position(|&k| k == lower).map(|i| (r, i)))
        else {
            continue;
        };
        let mut add = |row: usize, col: isize| {
            if let Some(&k) = rows
                .get(row)
                .and_then(|row| usize::try_from(col).ok().and_then(|c| row.get(c)))
            {
                if k != lower && k.is_alphabetic() == lower.is_alphabetic() && !out.contains(&k) {
                    out.push(k);
                }
            }
        };
        let i = i as isize;
        add(r, i - 1);
        add(r, i + 1);
        if r > 0 {
            add(r - 1, i);
            add(r - 1, i + 1);
        }
        add(r + 1, i - 1);
        add(r + 1, i);
        break;
    }
    if upper {
        out.iter()
            .map(|k| k.to_uppercase().next().unwrap_or(*k))
            .collect()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_on_both_layouts() {
        let n = neighbours('g');
        for k in ['f', 'h', 't', 'y', 'v', 'b'] {
            assert!(n.contains(&k), "{k} missing from {n:?}");
        }
        assert!(neighbours('к').contains(&'у'));
        assert!(neighbours('Q').iter().all(|c| c.is_uppercase()));
        assert!(neighbours('!').is_empty());
        assert!(!neighbours('a').contains(&'a'));
    }
}
