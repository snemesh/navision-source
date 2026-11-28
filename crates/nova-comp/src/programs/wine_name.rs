// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The name of a Windows program running under Wine, for an app without a
//! .desktop file: its .exe. Proton names every window of the programs it
//! runs `steam_app_default` (or `steam_app_N`), so the app id says nothing —
//! the dock showed Battle.net as a tile «S».
//!
//! The .exe is the first word of the process's command line
//! (`C:\Program Files (x86)\Battle.net\Battle.net.exe`). The process name
//! is not enough: Chromium-based programs (Battle.net) rename their main
//! thread `CrBrowserMain`.

/// The program's name in `path`, if it names a Windows program
/// (`C:\…\Battle.net.exe` → `Battle.net`); `None` for anything else.
fn exe_name(path: &str) -> Option<String> {
    let file = path.trim().rsplit(['\\', '/']).next()?;
    let stem = file.len().checked_sub(4).filter(|&i| file.is_char_boundary(i) && file[i..].eq_ignore_ascii_case(".exe"))?;
    let name = file[..stem].trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The program `cmdline` (`/proc/PID/cmdline`: words ending in NUL) runs.
fn first_word(cmdline: &[u8]) -> String {
    let word = cmdline.split(|&b| b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(word).into_owned()
}

/// The name of process `pid` if it is a Windows program: by its command
/// line, else by its process name. Reads /proc: call it off the main thread.
pub fn program_name(pid: u32) -> Option<String> {
    let by_cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok().and_then(|line| exe_name(&first_word(&line)));
    by_cmdline.or_else(|| exe_name(&std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_program_is_named_after_its_exe() {
        assert_eq!(exe_name("C:\\Program Files (x86)\\Battle.net\\Battle.net.exe").as_deref(), Some("Battle.net"));
        assert_eq!(exe_name("Battle.net.exe\n").as_deref(), Some("Battle.net"), "a process name");
        assert_eq!(exe_name("/home/u/Games/Hearthstone.EXE").as_deref(), Some("Hearthstone"));
        assert_eq!(exe_name("CrBrowserMain"), None, "Chromium's main thread says nothing");
        assert_eq!(exe_name("/usr/bin/telegram-desktop"), None, "not a Windows program");
        assert_eq!(exe_name("C:\\.exe"), None, "no name before it");
        assert_eq!(exe_name("ключ.exe").as_deref(), Some("ключ"));
    }

    #[test]
    fn the_program_is_the_first_word_of_the_command_line() {
        assert_eq!(first_word(b"C:\\Program Files (x86)\\Battle.net\\Battle.net.exe\0--from-launcher\0"), "C:\\Program Files (x86)\\Battle.net\\Battle.net.exe");
        assert_eq!(first_word(b""), "");
    }

    #[test]
    fn this_process_is_not_a_windows_program() {
        assert_eq!(program_name(std::process::id()), None);
    }
}
