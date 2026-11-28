// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! umu-launcher and Proton, as Lutris, Heroic and `umu-run` start Windows
//! programs: on the first start after a Proton release umu downloads it
//! («INFO: Downloading GE-Proton11-12-x86_64.tar.gz...», the file it writes
//! after «DEBUG: Writing: ….parts»), unpacks it («INFO: Extracting …»),
//! Proton upgrades the prefix («Proton: Upgrading prefix from …») and at
//! last starts the program in Wine («Proton: Executable is …»).

use super::{Progress, Reader};
use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Umu {
    /// The file the download under way writes.
    parts: Option<PathBuf>,
}

/// «GE-Proton11-12» of «GE-Proton11-12-x86_64.tar.gz...».
fn tool_name(file: &str) -> &str {
    let file = file.trim().trim_end_matches("...").trim_end_matches('…');
    let file = [".tar.gz", ".tar.xz", ".tar.zst", ".tar", ".zip"].iter().fold(file, |f, ext| f.strip_suffix(ext).unwrap_or(f));
    file.strip_suffix("-x86_64").unwrap_or(file)
}

/// What follows `word` in `line`, when it has it.
fn after<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    line.find(word).map(|at| &line[at + word.len()..])
}

impl Reader for Umu {
    fn line(&mut self, line: &str, p: &mut Progress) -> bool {
        if let Some(file) = after(line, "INFO: Downloading ") {
            // The checksum file comes first and takes no time.
            if file.contains(".sha") {
                return false;
            }
            self.parts = None;
            return p.begin(format!("Загрузка {}", tool_name(file)));
        }
        if let Some(path) = after(line, "DEBUG: Writing: ") {
            self.parts = Some(PathBuf::from(path.trim()));
            return false;
        }
        if let Some(file) = after(line, "INFO: Extracting ") {
            self.parts = None;
            return p.begin(format!("Распаковка {}", tool_name(file)));
        }
        if line.contains("Proton: Upgrading prefix") {
            return p.begin("Обновление префикса Wine");
        }
        if line.contains("Proton: Executable is") {
            self.parts = None;
            return p.begin("Запуск в Wine");
        }
        false
    }

    fn download(&self) -> Option<PathBuf> {
        self.parts.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What umu and Proton wrote on the start of 2026-11-10 that updated GE-Proton.
    const START: &str = "\
[umu.umu_run:864] INFO: umu-launcher version 1.4.4
[umu.umu_proton:360] INFO: Downloading GE-Proton11-12-x86_64.sha512sum...
[umu.umu_proton:414] INFO: Downloading GE-Proton11-12-x86_64.tar.gz...
[umu.umu_proton:432] DEBUG: Writing: /home/me/.cache/umu/.44v4htgo/GE-Proton11-12-x86_64.tar.gz.parts
[umu.umu_proton:457] INFO: GE-Proton11-12-x86_64.tar.gz: SHA512 is OK
[umu.umu_proton:617] INFO: Extracting GE-Proton11-12-x86_64.tar.gz...
[umu.umu_runtime:378] INFO: steamrt4 is up to date
Proton: Upgrading prefix from GE-Proton11-11 to 11.0-100 with GE-Proton11-12 (/home/me/Games/battlenet/)
Proton: Removing stale vkd3d dll /home/me/Games/battlenet/pfx//drive_c/windows/system32/libvkd3d-1.dll
Proton: /home/me/Games/battlenet/drive_c/Program Files (x86)/Battle.net/Battle.net Launcher.exe
Proton: Executable is a unix path, launching with 'umu.exe'.
fsync: up and running.";

    #[test]
    fn a_proton_update_reads_as_its_steps() {
        let (mut umu, mut p) = (Umu::default(), Progress::default());
        let mut parts = None;
        for line in START.lines() {
            umu.line(line, &mut p);
            if line.contains("Writing") {
                parts = umu.download();
            }
        }
        assert_eq!(p.steps, ["Загрузка GE-Proton11-12", "Распаковка GE-Proton11-12", "Обновление префикса Wine", "Запуск в Wine"]);
        assert_eq!(parts, Some(PathBuf::from("/home/me/.cache/umu/.44v4htgo/GE-Proton11-12-x86_64.tar.gz.parts")));
        assert_eq!(umu.download(), None, "nothing downloads once Wine starts");
    }

    #[test]
    fn an_ordinary_start_is_one_step_and_other_lines_change_nothing() {
        let (mut umu, mut p) = (Umu::default(), Progress::default());
        assert!(!umu.line("[umu.umu_proton:541] INFO: GE-Proton is up to date", &mut p));
        assert!(!umu.line("Started initial process 2542652 from gamemoderun", &mut p));
        assert!(umu.line("Proton: Executable is inside wine prefix, launching normally.", &mut p));
        assert_eq!(p.steps, ["Запуск в Wine"]);
    }

    #[test]
    fn tool_names_lose_their_archive_and_arch() {
        assert_eq!(tool_name("SteamLinuxRuntime_4.tar.xz..."), "SteamLinuxRuntime_4");
        assert_eq!(tool_name("UMU-Proton-10.0-4.tar.gz..."), "UMU-Proton-10.0-4");
    }
}
