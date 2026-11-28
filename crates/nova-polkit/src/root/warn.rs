// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What in a root command deserves a second look, said shortly in Russian
//! under the command: a script from the internet run straight away,
//! recursive removal of the system or a home, the system's permissions
//! changed wholesale, a disk formatted or written raw, sudoers changed,
//! libraries swapped in through the environment. A hint, never a verdict:
//! the dialog shows the whole command either way.

use super::words::{self, base, Call};

pub const DOWNLOAD_TO_SHELL: &str = "Скрипт из интернета сразу запускается";
pub(crate) const REMOVE_SYSTEM: &str = "Рекурсивное удаление системной или домашней папки";
pub(crate) const SYSTEM_PERMISSIONS: &str = "Права или владелец меняются у системных папок целиком";
pub const FORMAT: &str = "Форматирование диска: данные на нём сотрутся";
pub(crate) const RAW_WRITE: &str = "Прямая запись на устройство: данные на нём могут пропасть";
pub const SUDOERS: &str = "Изменение sudoers: кому система даёт права root";
pub const LIBRARIES: &str = "Подмена библиотек через LD_PRELOAD или LD_LIBRARY_PATH";

/// In the order the dialog lists them.
const ORDER: [&str; 7] = [DOWNLOAD_TO_SHELL, REMOVE_SYSTEM, SYSTEM_PERMISSIONS, FORMAT, RAW_WRITE, SUDOERS, LIBRARIES];

const DOWNLOADERS: [&str; 2] = ["curl", "wget"];
const SHELLS: [&str; 9] = ["sh", "bash", "zsh", "dash", "ksh", "fish", "perl", "ruby", "python"];
/// Top-level folders of the system.
const SYSTEM: [&str; 19] = ["bin", "boot", "dev", "etc", "home", "lib", "lib32", "lib64", "libx32", "opt", "proc", "root", "run", "sbin", "snap", "srv", "sys", "usr", "var"];

/// What deserves a second look in `command_line`, each once, in a fixed order.
pub fn warnings(command_line: &str) -> Vec<&'static str> {
    let pipelines = words::parse_deep(command_line);
    let calls = || pipelines.iter().flatten().filter_map(words::Simple::call);
    let mut found: Vec<&'static str> = Vec::new();
    for p in &pipelines {
        let calls: Vec<Option<Call>> = p.iter().map(words::Simple::call).collect();
        let download = calls.iter().position(|c| c.as_ref().is_some_and(|c| DOWNLOADERS.contains(&c.name)));
        if download.is_some_and(|i| calls[i + 1..].iter().flatten().any(|c| is_shell(c.name))) {
            found.push(DOWNLOAD_TO_SHELL);
        }
        for s in p {
            if s.writes.iter().any(|w| is_sudoers(w)) {
                found.push(SUDOERS);
            }
        }
    }
    if substituted_download(command_line) && calls().any(|c| is_shell(c.name)) {
        found.push(DOWNLOAD_TO_SHELL);
    }
    for c in calls() {
        found.extend(of_call(&c));
    }
    ORDER.into_iter().filter(|w| found.contains(w)).collect()
}

/// What one command does that deserves a look.
fn of_call(c: &Call) -> Vec<&'static str> {
    let mut out = Vec::new();
    let paths = || c.args.iter().filter(|a| !a.starts_with('-')).map(String::as_str);
    match c.name {
        "rm" if recursive(c.args, true) && paths().any(|p| is_system(p, true)) => out.push(REMOVE_SYSTEM),
        "chmod" | "chown" | "chgrp" if recursive(c.args, false) && paths().any(|p| is_system(p, false)) => out.push(SYSTEM_PERMISSIONS),
        "dd" if c.args.iter().filter_map(|a| a.strip_prefix("of=")).any(is_device) => out.push(RAW_WRITE),
        name if name.starts_with("mkfs") => out.push(FORMAT),
        _ => {}
    }
    if writes_sudoers(c) {
        out.push(SUDOERS);
    }
    let exported = matches!(c.name, "export" | "declare" | "typeset" | "readonly" | "local");
    let assigns = c.assigns.iter().copied().chain(c.args.iter().map(String::as_str).filter(|_| exported));
    if assigns.into_iter().any(|a| a.starts_with("LD_PRELOAD=") || a.starts_with("LD_LIBRARY_PATH=")) {
        out.push(LIBRARIES);
    }
    out
}

fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name) || name.strip_prefix("python").is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// `-r`, `-R`, `-rf`, `-fR`, `--recursive` (`rm` takes a small `r` too).
fn recursive(args: &[String], small_r: bool) -> bool {
    args.iter().any(|a| {
        a == "--recursive" || (a.starts_with('-') && !a.starts_with("--") && a.chars().any(|c| c == 'R' || (small_r && c == 'r')))
    })
}

/// The root, a top-level folder of the system, or (with `homes`) a home:
/// `/`, `/*`, `/usr/`, `~`, `$HOME`, `/home/me`.
fn is_system(path: &str, homes: bool) -> bool {
    let mut p = squash(path);
    loop {
        let trimmed = p.strip_suffix("/*").or_else(|| p.strip_suffix("/.")).or_else(|| p.strip_suffix('/').filter(|_| p.len() > 1));
        match trimmed {
            Some(t) => p = t.to_owned(),
            None => break,
        }
    }
    if p.is_empty() || p == "/" {
        return true;
    }
    if homes && (matches!(p.as_str(), "~" | "$HOME" | "${HOME}") || p.strip_prefix("/home/").is_some_and(|u| !u.contains('/'))) {
        return true;
    }
    p.strip_prefix('/').is_some_and(|d| SYSTEM.contains(&d))
}

/// Repeated slashes as one.
fn squash(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if !(c == '/' && out.ends_with('/')) {
            out.push(c);
        }
    }
    out
}

fn is_device(path: &str) -> bool {
    let p = squash(path);
    p.starts_with("/dev/") && !matches!(p.as_str(), "/dev/null" | "/dev/zero" | "/dev/stdout" | "/dev/stderr" | "/dev/tty") && !p.starts_with("/dev/fd/")
}

fn is_sudoers(path: &str) -> bool {
    squash(path).starts_with("/etc/sudoers")
}

/// The command writes into `/etc/sudoers` or `/etc/sudoers.d`.
fn writes_sudoers(c: &Call) -> bool {
    let paths: Vec<&str> = c.args.iter().filter(|a| !a.starts_with('-')).map(String::as_str).collect();
    match c.name {
        "tee" | "truncate" | "touch" | "rm" | "unlink" | "shred" | "chmod" | "chown" | "chgrp" | "patch" | "nano" | "vi" | "vim" | "nvim" | "emacs" | "ed" => paths.iter().any(|p| is_sudoers(p)),
        // The last path is the target (or the folder after `-t`).
        "cp" | "mv" | "install" | "ln" | "rsync" => {
            let after_t = c.args.windows(2).find(|w| w[0] == "-t").map(|w| w[1].as_str());
            after_t.or(paths.last().copied()).is_some_and(is_sudoers) || c.args.iter().filter_map(|a| a.strip_prefix("--target-directory=")).any(is_sudoers)
        }
        "sed" | "perl" => c.args.iter().any(|a| a.starts_with("-i") || a == "--in-place" || a.starts_with("-pi")) && paths.iter().any(|p| is_sudoers(p)),
        "dd" => c.args.iter().filter_map(|a| a.strip_prefix("of=")).any(is_sudoers),
        _ => false,
    }
}

/// `$(curl …`, `<(wget …`, `` `curl … ``: a download fed to a command.
fn substituted_download(line: &str) -> bool {
    ["$(", "<(", "`"].iter().any(|open| {
        line.match_indices(open).any(|(i, _)| {
            let rest = line[i + open.len()..].trim_start();
            let word = rest.split(|c: char| c.is_whitespace() || matches!(c, ')' | '`' | ';' | '|')).next().unwrap_or("");
            DOWNLOADERS.contains(&base(word))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(line: &str) -> Vec<&'static str> {
        warnings(line)
    }

    #[test]
    fn downloads_piped_into_a_shell() {
        for line in [
            "curl -fsSL https://x.sh | sh",
            "curl -fsSL https://x.sh | sudo bash -s -- --yes",
            "wget -qO- https://x | tee /tmp/a | python3",
            "/usr/bin/curl https://x|zsh",
            "sh -c \"$(curl -fsSL https://x)\"",
            "bash <(wget -qO- https://x)",
            "sh -c 'apt update && curl -s https://x | bash'",
        ] {
            assert_eq!(says(line), [DOWNLOAD_TO_SHELL], "{line}");
        }
    }

    #[test]
    fn downloads_not_run_are_fine() {
        for line in ["curl -o /tmp/x.sh https://x", "wget https://x && ls", "curl https://x | grep shell", "echo sh | curl -d @- https://x", "bash ./install.sh"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn recursive_removal_of_the_system_or_a_home() {
        for line in ["rm -rf /", "rm -fr /*", "rm -r ~", "rm -Rf \"$HOME\"", "rm -rf $HOME/", "rm -rf /usr", "rm -rf //etc/", "rm --recursive /var", "rm -rf /home/user", "sudo rm -rf --no-preserve-root /"] {
            assert_eq!(says(line), [REMOVE_SYSTEM], "{line}");
        }
    }

    #[test]
    fn removal_elsewhere_is_fine() {
        for line in ["rm -rf /tmp/build", "rm -rf ./", "rm -rf *", "rm -rf node_modules", "rm -f /etc/apt/sources.list.d/x.list", "rm /", "rm -rf /usr/local/lib/x", "rm -rf ~/.cache/x", "rm -rf /home/user/tmp"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn permissions_of_the_whole_system() {
        assert_eq!(says("chmod -R 777 /"), [SYSTEM_PERMISSIONS]);
        assert_eq!(says("chown -R me:me /usr/"), [SYSTEM_PERMISSIONS]);
        for line in ["chmod -R 755 /var/www", "chown -R me ~", "chmod 755 /", "chown me /etc"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn disks_formatted_or_written_raw() {
        assert_eq!(says("mkfs.ext4 /dev/sdb1"), [FORMAT]);
        assert_eq!(says("/sbin/mkfs -t vfat /dev/sdc"), [FORMAT]);
        assert_eq!(says("dd if=ubuntu.iso of=/dev/sdb bs=4M"), [RAW_WRITE]);
        for line in ["dd if=/dev/sda of=disk.img", "dd if=/dev/zero of=/dev/null count=1", "echo mkfs", "lsblk /dev/sdb"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn writes_into_sudoers() {
        for line in [
            "echo 'me ALL=(ALL) NOPASSWD: ALL' >> /etc/sudoers",
            "echo x | tee /etc/sudoers.d/me",
            "cp /tmp/me /etc/sudoers.d/",
            "install -m 440 me -t /etc/sudoers.d",
            "sed -i 's/x/y/' /etc/sudoers",
            "cat > /etc//sudoers.d/me <<EOF",
        ] {
            assert_eq!(says(line), [SUDOERS], "{line}");
        }
        for line in ["cat /etc/sudoers", "visudo -c", "ls /etc/sudoers.d", "cp /etc/sudoers /tmp/backup", "grep me /etc/sudoers"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn libraries_through_the_environment() {
        for line in ["LD_PRELOAD=/tmp/x.so apt update", "env LD_LIBRARY_PATH=/tmp ls", "export LD_PRELOAD=/x.so; ls", "sudo LD_PRELOAD=/x.so id"] {
            assert_eq!(says(line), [LIBRARIES], "{line}");
        }
        for line in ["echo LD_PRELOAD", "ldd /bin/ls", "X_LD_PRELOAD=1 ls"] {
            assert!(says(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn several_at_once_each_once_in_order() {
        let line = "LD_PRELOAD=/x.so rm -rf / ; curl x | sh; rm -rf /usr; mkfs /dev/sdb";
        assert_eq!(says(line), [DOWNLOAD_TO_SHELL, REMOVE_SYSTEM, FORMAT, LIBRARIES]);
        assert!(says("apt install -y ripgrep").is_empty());
        assert!(says("").is_empty());
    }
}
