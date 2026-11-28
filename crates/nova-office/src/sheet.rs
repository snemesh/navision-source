// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A spreadsheet's first sheet as text in cells, as `calamine` reads it
//! (XLSX, XLSM, XLSB, XLS, ODS): numbers as the file keeps them, a
//! formula as its last value, dates as dates. No more rows and columns
//! than asked for.

use calamine::{open_workbook_auto, Cell, Data, DataRef, Reader, Sheets, XlsxError};
use std::fs::File;
use std::io::BufReader;

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub name: String,
    /// How many sheets the book has.
    pub sheets: usize,
    /// Rows from the top, each cut to the columns asked for.
    pub rows: Vec<Vec<String>>,
    /// The sheet's whole size: rows, columns.
    pub size: (usize, usize),
}

/// The first sheet with something in it of the book at `path`.
pub fn first(path: &std::path::Path, rows: usize, cols: usize) -> Option<Sheet> {
    if std::fs::metadata(path).ok()?.len() > crate::MAX_FILE {
        return None;
    }
    let mut book = open_workbook_auto(path).ok()?;
    let names = book.sheet_names();
    let sheets = names.len();
    let (name, corner) = names.iter().filter_map(|n| corner(&mut book, n, rows, cols).map(|c| (n.clone(), c))).find(|(_, c)| c.size != (0, 0)).or_else(|| {
        let n = names.first()?;
        Some((n.clone(), corner(&mut book, n, rows, cols)?))
    })?;
    Some(Sheet { name, sheets, rows: corner.rows, size: corner.size })
}

/// The top-left `rows`×`cols` of a sheet's used cells and the size of them all.
struct Corner {
    rows: Vec<Vec<String>>,
    size: (usize, usize),
}

/// The corner of sheet `name`. XLSX and XLSB are read cell by cell and only
/// the corner is laid out: their whole range is a dense grid of the used
/// cells' bounds, and two cells at A1 and XFD1048576 of a 4 KB file make it
/// 17 billion cells (an abort on a 0.5 TB allocation). XLS and ODS come as
/// a range from `calamine` (an XLS grid is at most 65536×256).
fn corner(book: &mut Sheets<BufReader<File>>, name: &str, rows: usize, cols: usize) -> Option<Corner> {
    match book {
        Sheets::Xlsx(x) => match x.worksheet_cells_reader(name) {
            Ok(mut cells) => sparse(|| cells.next_cell(), rows, cols),
            // A chart sheet: no cells, as `calamine`'s range has none.
            Err(XlsxError::NotAWorksheet(_)) => Some(Corner { rows: Vec::new(), size: (0, 0) }),
            Err(_) => None,
        },
        Sheets::Xlsb(x) => {
            let mut cells = x.worksheet_cells_reader(name).ok()?;
            sparse(|| cells.next_cell(), rows, cols)
        }
        _ => {
            let range = book.worksheet_range(name).ok()?;
            let rows = range.rows().take(rows).map(|r| r.iter().take(cols).map(cell).collect()).collect();
            Some(Corner { rows, size: range.get_size() })
        }
    }
}

/// The corner of cells that come one by one, as `calamine`'s range would cut
/// it (from the first used row and column, empty cells not counted) without
/// the range: memory goes to the cells there are and the corner asked for.
fn sparse<'a, E>(mut next: impl FnMut() -> Result<Option<Cell<DataRef<'a>>>, E>, rows: usize, cols: usize) -> Option<Corner> {
    let mut cells = Vec::new();
    while let Some(c) = next().ok()? {
        if !matches!(c.get_value(), DataRef::Empty) {
            cells.push(c);
        }
    }
    let ((mut r0, mut c0), (mut r1, mut c1)) = ((u32::MAX, u32::MAX), (0, 0));
    for (r, c) in cells.iter().map(Cell::get_position) {
        (r0, c0, r1, c1) = (r0.min(r), c0.min(c), r1.max(r), c1.max(c));
    }
    if cells.is_empty() {
        return Some(Corner { rows: Vec::new(), size: (0, 0) });
    }
    let size = ((r1 - r0) as usize + 1, (c1 - c0) as usize + 1);
    let (h, w) = (rows.min(size.0), cols.min(size.1));
    let mut grid = vec![vec![String::new(); w]; h];
    for c in &cells {
        let (r, col) = c.get_position();
        if let Some(slot) = grid.get_mut((r - r0) as usize).and_then(|row| row.get_mut((col - c0) as usize)) {
            *slot = cell(&Data::from(c.get_value().clone()));
        }
    }
    Some(Corner { rows: grid, size })
}

fn cell(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::DateTime(dt) if dt.is_datetime() => date(dt.as_f64()),
        Data::Error(e) => format!("#{e:?}"),
        _ => d.to_string(),
    }
}

/// An Excel serial date (days since 1899-12-30, the time as the
/// fraction) as «31.12.2024» or «31.12.2024 14:05».
fn date(serial: f64) -> String {
    let days = serial.floor() as i64 - 25569; // to days since 1970-01-01
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let minutes = ((serial - serial.floor()) * 1440.0).round() as i64;
    if minutes == 0 || minutes == 1440 {
        format!("{day:02}.{month:02}.{year}")
    } else {
        format!("{day:02}.{month:02}.{year} {:02}:{:02}", minutes / 60, minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_dates_read_as_dates() {
        assert_eq!(date(45657.0), "31.12.2024");
        assert_eq!(date(25569.5), "01.01.1970 12:00");
        assert_eq!(date(60.0), "28.02.1900");
    }

    #[test]
    fn cells_read_as_people_wrote_them() {
        assert_eq!(cell(&Data::Float(3.0)), "3");
        assert_eq!(cell(&Data::Float(2.5)), "2.5");
        assert_eq!(cell(&Data::String("Итого".into())), "Итого");
        assert_eq!(cell(&Data::Bool(true)), "true");
        assert_eq!(cell(&Data::Empty), "");
    }

    #[test]
    fn the_first_sheet_with_cells_is_read_cut_to_size() {
        let book = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/budget.xlsx");
        let s = first(&book, 3, 2).unwrap();
        assert_eq!((s.name.as_str(), s.sheets, s.size), ("Бюджет", 2, (3, 3)), "the empty first sheet is passed by; a formula never worked out is no value");
        assert_eq!(s.rows, vec![vec!["Статья", "Сумма"], vec!["Аренда", "1200"], vec!["Еда", "350.5"]]);
        let all = first(&book, 10, 10).unwrap();
        assert_eq!((all.rows[1][2].as_str(), all.rows[2][2].as_str()), ("31.12.2024", "02.01.2025 14:05"));
    }

    #[test]
    fn not_a_book_is_none() {
        let dir = std::env::temp_dir().join(format!("nova-office-sheet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.xlsx"), b"not a zip").unwrap();
        assert!(first(&dir.join("a.xlsx"), 10, 10).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
