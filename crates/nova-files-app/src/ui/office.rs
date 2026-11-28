// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Quick Look of office files: a Word document as its paragraphs on a
//! page (headings bold, lines wrapped), a spreadsheet as its top left
//! cells under column letters, as Numbers and Excel show a sheet.

use super::F;
use nova_anim::RectF;
use nova_app::Measure;
use nova_office::{docx::Para, sheet::Sheet};
use nova_paint::wrap;

/// A paragraph's line, and the room between paragraphs, logical px.
const LINE: f32 = 19.0;
const PARA_GAP: f32 = 8.0;
/// A sheet's row, its numbers' column, a column's narrowest and widest.
const ROW: f32 = 24.0;
const NUMBERS_W: f32 = 34.0;
const COL_MIN: f32 = 48.0;
const COL_MAX: f32 = 220.0;
/// Room each side of a cell's text.
const CELL_PAD: f32 = 8.0;

/// The paragraphs on a sheet of paper filling `card`, cut at its foot.
pub(super) fn document(f: &mut F, paras: &[Para], card: RectF, m: &mut dyn Measure) {
    f.field_glass("qldoc", card, 12.0, false);
    let (x, w) = (card.x + 22.0, card.w - 44.0);
    let bottom = card.y + card.h - 18.0;
    let mut y = card.y + 18.0;
    for p in paras {
        let style = if p.heading { f.ts(15.0, 650, f.text1()) } else { f.ts(13.0, 400, f.text1()) };
        let line = if p.heading { LINE + 3.0 } else { LINE };
        let room = ((bottom - y) / line).floor() as usize;
        if room == 0 {
            break;
        }
        for l in wrap::lines(&p.text, w, room, &style, m).lines {
            f.line(x, y, line, l, style);
            y += line;
        }
        y += PARA_GAP;
    }
}

/// The sheet's top left in `card`: column letters over, row numbers
/// beside, each column as wide as its widest cell shown (within bounds).
pub(super) fn table(f: &mut F, sheet: &Sheet, card: RectF, m: &mut dyn Measure) {
    f.field_glass("qlsheet", card, 12.0, false);
    let cell = f.ts(12.5, 400, f.text1());
    let head = f.ts(11.5, 500, f.text2());
    let rows = (((card.h - 12.0) / ROW).floor() as usize).saturating_sub(1).min(sheet.rows.len());
    let cols = sheet.rows.iter().take(rows).map(Vec::len).max().unwrap_or(0);
    let mut widths = Vec::new();
    let mut x = card.x + 6.0 + NUMBERS_W;
    for c in 0..cols {
        if x >= card.x + card.w - 6.0 {
            break;
        }
        let widest = sheet.rows.iter().take(rows).filter_map(|r| r.get(c)).map(|t| m.text_width(t, &cell)).fold(0.0, f32::max);
        let w = (widest + 2.0 * CELL_PAD).clamp(COL_MIN, COL_MAX).min(card.x + card.w - 6.0 - x);
        widths.push((x, w));
        x += w;
    }
    let top = card.y + 6.0;
    for (c, (x, w)) in widths.iter().enumerate() {
        let letter = column_name(c);
        let tw = m.text_width(&letter, &head);
        f.line(x + (w - tw) / 2.0, top, ROW, letter, head);
    }
    let right = widths.last().map_or(card.x + 6.0 + NUMBERS_W, |(x, w)| x + w);
    for (r, row) in sheet.rows.iter().take(rows).enumerate() {
        let y = top + ROW * (r + 1) as f32;
        f.rule(&format!("qlrow{r}"), card.x + 6.0, y, right - card.x - 6.0);
        let n = (r + 1).to_string();
        let nw = m.text_width(&n, &head);
        f.line(card.x + 6.0 + NUMBERS_W - CELL_PAD - nw, y, ROW, n, head);
        for (text, (x, w)) in row.iter().zip(&widths) {
            if text.is_empty() {
                continue;
            }
            let shown = m.ellipsize(text, w - 2.0 * CELL_PAD, &cell);
            // Numbers to the right, as a sheet keeps them.
            let at = if is_number(text) { x + w - CELL_PAD - m.text_width(&shown, &cell) } else { x + CELL_PAD };
            f.line(at, y, ROW, shown, cell);
        }
    }
    if sheet.sheets > 1 || sheet.size.0 > rows || sheet.size.1 > widths.len() {
        let more = f.ts(11.5, 400, f.text2());
        let words = format!("«{}» · {} × {} · листов: {}", sheet.name, sheet.size.0, sheet.size.1, sheet.sheets);
        let words = m.ellipsize(&words, card.w - 24.0, &more);
        f.line(card.x + 12.0, card.y + card.h - ROW, ROW - 4.0, words, more);
    }
}

/// The column's name as a sheet calls it: A…Z, AA…
fn column_name(mut c: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

fn is_number(s: &str) -> bool {
    s.replace(',', ".").parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_named_as_a_sheet_names_them() {
        assert_eq!([0, 1, 25, 26, 27, 51, 52, 701, 702].map(column_name), ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"]);
        assert!(is_number("1200") && is_number("350,5") && !is_number("Итого"));
    }
}
