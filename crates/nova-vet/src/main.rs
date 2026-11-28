// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-vet <folder> [--json] [--model] [--name NAME] [--origin WHERE]`:
//! the check of a skill or a plugin from a shell — for agents, for the
//! watcher of the agents' folders and for people. Prints the findings (or
//! the report as JSON) and exits 0 when safe, 1 with questions, 2 when
//! dangerous, 3 when it could not check. `--model` adds the model's reading.

use nova_vet::{vet, Kind, Package, Report, Severity, Stop, Verdict};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: nova-vet <folder> [--json] [--model] [--name NAME] [--origin WHERE]";

fn main() -> ExitCode {
    nova_panic::install_default();
    let mut args = std::env::args().skip(1);
    let (mut root, mut json, mut model, mut name, mut origin) = (None, false, false, None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--json" => json = true,
            "--model" => model = true,
            "--name" => name = args.next(),
            "--origin" => origin = args.next(),
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if root.is_none() && !a.starts_with('-') => root = Some(PathBuf::from(a)),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(3);
            }
        }
    }
    let Some(root) = root.and_then(|r| r.canonicalize().ok()).filter(|r| r.is_dir()) else {
        eprintln!("nova-vet: no such folder\n{USAGE}");
        return ExitCode::from(3);
    };
    let kind = if root.join(".claude-plugin").is_dir() { Kind::Plugin } else { Kind::Skill };
    let name = name.unwrap_or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let package = Package { origin: origin.unwrap_or_else(|| root.display().to_string()), root, kind, name };
    let stop = Stop::new();
    let mut checkers = nova_vet::offline_with(stop.clone());
    if model {
        checkers.push(nova_vet::model(stop));
    }
    let report = vet(&package, &checkers);
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("nova-vet: {err}");
                return ExitCode::from(3);
            }
        }
    } else {
        print(&package, &report);
    }
    ExitCode::from(match report.verdict {
        Verdict::Safe => 0,
        Verdict::Questions => 1,
        Verdict::Danger => 2,
    })
}

/// The report for a person.
fn print(package: &Package, report: &Report) {
    println!("{} ({}): {:?}", package.name, package.root.display(), report.verdict);
    for f in &report.findings {
        let mark = match f.severity {
            Severity::Danger => "DANGER  ",
            Severity::Question => "QUESTION",
            Severity::Note => "note    ",
        };
        let at = match f.line {
            Some(l) => format!("{}:{l}", f.file.display()),
            None => f.file.display().to_string(),
        };
        println!("{mark} {:<22} {at}\n         {}\n         {}", f.rule, f.why, f.excerpt);
    }
    for r in report.ran.iter().filter(|r| r.skipped.is_some()) {
        println!("skipped  {}: {}", r.checker, r.skipped.as_deref().unwrap_or(""));
    }
}
