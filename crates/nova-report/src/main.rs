// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-report`: make «Отчёт о системе» once and save it as a Markdown
//! file — from Settings (the compositor starts it with `--json` and reads
//! its last line), or by hand from a console when the screen will not draw;
//! and the check at login (`--gpu-check`), which the compositor starts once
//! a session on a monitor and whose offer it shows.

use nova_report::{collect, host::Machine, issue, markdown, outcome, save, Options};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "nova-report [--out DIR] [--print] [--json] [--explicit-sync yes|no]
  Make a report of this machine (hardware, drivers, resources, this boot's errors,
  NovaOS's logs) and save it as novaos-report-<date>.md in DIR (Documents by default).
  Nothing is sent anywhere.
  --print   write the report to stdout instead of a file
  --json    after saving, print what the page of Settings shows as one JSON line
  --explicit-sync yes|no   what the compositor that asked takes (it says so itself)
nova-report --gpu-check [--json] [--driver DRM --renderer GL]
  Only the graphics: what is wrong with the driver that scripts/install-gpu fixes
  (--json: the offer as one JSON line, as the compositor reads it at login).
nova-report --gpu-dismiss KEY
  Do not offer the fix of KEY again (until the problem changes).";

struct Args {
    out: Option<PathBuf>,
    print: bool,
    json: bool,
    explicit_sync: Option<bool>,
    gpu_check: bool,
    driver: Option<String>,
    renderer: Option<String>,
    gpu_dismiss: Option<String>,
}

fn parse(args: Vec<String>) -> Result<Args, String> {
    let mut a = Args { out: None, print: false, json: false, explicit_sync: None, gpu_check: false, driver: None, renderer: None, gpu_dismiss: None };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => a.out = Some(PathBuf::from(it.next().ok_or("--out needs a folder")?)),
            "--print" => a.print = true,
            "--json" => a.json = true,
            "--explicit-sync" => {
                a.explicit_sync = match it.next().as_deref() {
                    Some("yes") => Some(true),
                    Some("no") => Some(false),
                    _ => return Err("--explicit-sync takes yes or no".into()),
                }
            }
            "--gpu-check" => a.gpu_check = true,
            "--driver" => a.driver = Some(it.next().ok_or("--driver needs the DRM driver's name")?),
            "--renderer" => a.renderer = Some(it.next().ok_or("--renderer needs the GL renderer's string")?),
            "--gpu-dismiss" => a.gpu_dismiss = Some(it.next().ok_or("--gpu-dismiss needs the offer's key")?),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

/// How long the whole report may take. Why: it reads for a few seconds;
/// each program it asks has its own limit, but reading `/proc`, `/sys`, the
/// logs and `statvfs` of the mounts has none, and a mount that stopped
/// answering (NFS, CIFS) holds such a read for ever. What it cuts: the
/// program says which part it was reading and how long it waited, and
/// ends; Settings shows that and the button works again.
const WHOLE_WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// Ends the program once [`WHOLE_WAIT`] is past: the thread sleeps until then.
fn watchdog() {
    let _ = nova_panic::spawn("report-watchdog", || {
        std::thread::sleep(WHOLE_WAIT);
        let i = nova_report::probe::READING.load(std::sync::atomic::Ordering::Relaxed);
        let part = nova_report::probe::ALL.get(i).map_or("?", |(name, _)| name);
        eprintln!("nova-report: не уложился в {} с: завис на части «{part}» (например, не отвечает сетевой диск)", WHOLE_WAIT.as_secs());
        std::process::exit(1);
    });
}

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("nova-report: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    watchdog();
    if let Some(key) = &args.gpu_dismiss {
        return match nova_report::fix::dismiss(&nova_report::host::Host::state(&Machine::default()), key) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nova-report: cannot remember the dismissed offer: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if args.gpu_check {
        return gpu_check(&args);
    }
    let report = collect(&Machine::default(), Options { explicit_sync: args.explicit_sync });
    if args.print {
        print!("{}", markdown::render(&report));
        return ExitCode::SUCCESS;
    }
    let dir = args.out.unwrap_or_else(|| nova_paths::user_dirs::folder("DOCUMENTS"));
    let path = match save(&report, &dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("nova-report: cannot save the report in {}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
    };
    if args.json {
        match serde_json::to_string(&outcome(&report, &path)) {
            Ok(line) => println!("{line}"),
            Err(e) => {
                eprintln!("nova-report: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        println!("Отчёт сохранён: {}\n{}.", path.display(), markdown::headline(&report));
        for f in &report.findings {
            println!("  {} [{}]: {}", f.kind.word(), f.area.word(), f.title);
        }
        println!("Файл можно отправить самому. Issue на GitHub ({}): откройте адрес, приложите файл:\n{}", issue::repo(), outcome(&report, &path).issue_url);
    }
    ExitCode::SUCCESS
}

/// The check at login: the offer, as JSON for the compositor or in words.
fn gpu_check(args: &Args) -> ExitCode {
    let drawing = args.driver.clone().zip(args.renderer.clone());
    let (offer, findings) = nova_report::gpu_check(&Machine::default(), drawing);
    if args.json {
        return match serde_json::to_string(&offer) {
            Ok(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("nova-report: {e}");
                ExitCode::FAILURE
            }
        };
    }
    for f in &findings {
        println!("{} [{}]: {}", f.kind.word(), f.area.word(), f.title);
        if !f.advice.is_empty() {
            println!("    {}", f.advice);
        }
    }
    if offer.key.is_empty() {
        println!("Видеокарта и драйвер: чинить нечего.");
    } else {
        println!("Видеокарта: {}. Починить — {}{}:\n  sudo /usr/lib/novaos/current/scripts/install-gpu", offer.problem, offer.does.join(", "),
            if offer.reboot { ", потом перезагрузка" } else { "" });
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let a = parse(vec!["--out".into(), "/tmp/x".into(), "--json".into(), "--explicit-sync".into(), "no".into()]).unwrap();
        assert_eq!((a.out, a.json, a.explicit_sync, a.print), (Some(PathBuf::from("/tmp/x")), true, Some(false), false));
        assert!(parse(vec!["--explicit-sync".into(), "maybe".into()]).is_err());
        assert!(parse(vec!["--what".into()]).is_err());
        let g = parse(vec!["--gpu-check".into(), "--json".into(), "--driver".into(), "amdgpu".into(), "--renderer".into(), "AMD Radeon".into()]).unwrap();
        assert!(g.gpu_check && g.json && g.driver.as_deref() == Some("amdgpu") && g.renderer.as_deref() == Some("AMD Radeon"));
        assert_eq!(parse(vec!["--gpu-dismiss".into(), "sleep".into()]).unwrap().gpu_dismiss.as_deref(), Some("sleep"));
    }
}
