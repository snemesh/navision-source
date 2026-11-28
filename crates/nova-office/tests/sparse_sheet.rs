// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A sheet whose few cells lie far apart is read cut to the corner asked
//! for, never laid out whole.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Set in the child this test starts under a memory limit.
const CHILD: &str = "NOVA_OFFICE_SPARSE_CHILD";
/// The child's address space, KiB: far more than a 4 KB book needs, far less
/// than the whole grid of A1..XFD1048576 (0.5 TB), so a regression aborts
/// the child, not the machine running the tests.
const LIMIT_KIB: u32 = 2_000_000;

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-office-sparse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn zip_of(path: &Path, files: &[(&str, &str)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// A book of one sheet with cells at A1 and XFD1048576, the last cell a sheet can have.
fn sparse_book(path: &Path) {
    zip_of(
        path,
        &[
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Лист1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1" t="inlineStr"><is><t>Итого</t></is></c></row><row r="1048576"><c r="XFD1048576"><v>2</v></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
}

/// The preview asks for a 3×2 corner of a 4 KB book whose two cells span
/// the whole 1048576×16384 sheet. Run in a child under `ulimit -v`: laying
/// the grid out would abort on a 0.5 TB allocation, and only the child dies.
#[test]
fn a_sparse_sheet_is_read_cut_to_size() {
    if std::env::var_os(CHILD).is_none() {
        let me = std::env::current_exe().unwrap();
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("ulimit -c 0; ulimit -v {LIMIT_KIB} && exec \"$0\" --exact a_sparse_sheet_is_read_cut_to_size --test-threads=1"))
            .arg(me)
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "the child reading the sparse sheet failed ({}):\n{log}", out.status);
        assert!(log.contains("1 passed"), "the child ran the test:\n{log}");
        return;
    }
    let dir = scratch();
    let path = dir.join("sparse.xlsx");
    sparse_book(&path);
    let size = std::fs::metadata(&path).unwrap().len();
    let sheet = nova_office::sheet::first(&path, 3, 2);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(size < 4096, "a tiny file: {size} bytes");
    let sheet = sheet.expect("the sheet reads");
    assert_eq!(sheet.size, (1_048_576, 16_384), "the size is the whole sheet's");
    assert_eq!(sheet.rows, vec![vec!["1", "Итого"], vec!["", ""], vec!["", ""]], "the corner asked for, and no more");
}
