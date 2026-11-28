// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Replay saved samples through the same report command that automation calls.

use serde_json::{json, Value};
use std::{fs, process::Command};

fn sample(group: &Value, n: usize, pass: Option<bool>) -> String {
    let mut row = group.clone();
    row["n"] = json!(n);
    row["pass"] = json!(pass.unwrap_or(false));
    if pass.is_none() {
        row["error"] = json!("CLI unavailable");
    }
    row.to_string()
}

fn report(flags: &[&str], rows: &[&str], expected: i32) -> String {
    let dir = std::env::temp_dir().join(format!("nova-eval-report-{}-{:?}", std::process::id(), std::thread::current().id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("results.jsonl"), rows.join("\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nova-eval")).args(flags).arg("--report").arg(&dir).output().unwrap();
    let summary = fs::read_to_string(dir.join("summary.md")).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(output.status.code(), Some(expected), "{rows:?}\n{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end(), summary.trim_end());
    summary
}

fn check_reports(flags: &[&str], group: Value, other_groups: &[Value]) {
    let report = |rows: &[&str], expected| report(flags, rows, expected);
    let pass = sample(&group, 1, Some(true));
    let fail = sample(&group, 2, Some(false));
    let another_pass = sample(&group, 3, Some(true));
    let error = sample(&group, 4, None);

    for other in other_groups {
        let other_error = sample(other, 1, None);
        assert!(report(&[&pass, &other_error], 1).contains('?'));
    }
    assert!(report(&[&error], 1).contains('?'));
    assert!(report(&[&pass, &error], 0).contains("✓ 1/1"));
    assert!(report(&[&pass, &fail, &error], 1).contains("✗ 1/2"));
    assert!(report(&[&pass, &fail, &another_pass, &error], 0).contains("✓ 2/3"));
    assert!(report(&[], 1).contains("Нет образцов"));
}

#[test]
fn dispatcher_report_requires_a_graded_majority_in_each_case() {
    let group = |case: &str| json!({"case": case, "kind": "control", "model": "fixture", "turns": [], "seconds": 1.0});
    check_reports(&[], group("first"), &[group("second")]);
}

fn desk(case: &str, manner: &str) -> Value {
    json!({"case": case, "manner": manner, "model": "fixture", "said": "Ночной режим", "seconds": 1.0})
}

#[test]
fn desk_report_requires_a_graded_majority_in_each_case_and_manner() {
    check_reports(&["--desk"], desk("night", "work"), &[desk("night", "human"), desk("files", "work")]);
}

#[test]
fn desk_report_requires_a_row_for_every_displayed_pair() {
    let pass = |case, manner| sample(&desk(case, manner), 1, Some(true));
    let rows = [pass("night", "work"), pass("night", "human"), pass("files", "work")];
    assert!(report(&["--desk"], &[&rows[0], &rows[1], &rows[2]], 1).contains("? 0/0"));
}
