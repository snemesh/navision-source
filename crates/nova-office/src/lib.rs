// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Office files at a glance, for Quick Look: the paragraphs of a DOCX
//! ([`docx`]) and the first sheet of a spreadsheet ([`sheet`]), read by
//! the libraries LibreOffice-free tools use (`zip` and `quick-xml` for
//! Word's XML, `calamine` for XLSX, XLS, XLSB and ODS). Only a glance:
//! no layout, no formulas worked out, no more than the caller asks for.
//! Blocks: read off the main thread.

pub mod docx;
pub mod sheet;

/// Bigger files are not looked into: a glance must stay quick.
pub const MAX_FILE: u64 = 100 << 20;

/// Whether `path`'s name says Word (`docx`) or a spreadsheet (`sheet`).
pub fn kind(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "docx" | "docm" => Some("docx"),
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" => Some("sheet"),
        _ => None,
    }
}
