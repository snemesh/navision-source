// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Placement of test desktops and the optional Linux account they run as.

pub fn app(id: &str) -> bool {
    id == super::APP_ID || id.starts_with("nova-stand-")
}

pub fn command(argv: &[String]) -> bool {
    argv.iter().any(|a| a == "--agent-desk" || a == "--stand")
        && argv.first().is_some_and(|p| std::path::Path::new(p).file_name().is_some_and(|n| n == "nova-comp"))
}

/// Local interactive accounts, excluding system accounts and root.
pub fn accounts() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_to_string("/etc/passwd").unwrap_or_default().lines().filter_map(|l| {
        let p: Vec<_> = l.split(':').collect();
        if p.len() != 7 || !(1000..65534).contains(&p[2].parse::<u32>().ok()?)
            || p[6].ends_with("nologin") || p[6].ends_with("/false") { return None; }
        Some(p[0].to_owned())
    }).collect();
    names.sort(); names.dedup(); names
}


/// Session helpers ship beside target/, independent of a custom tokens file.
pub fn script(name: &str, tokens: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let argv0 = std::env::args_os().next().map(std::path::PathBuf::from);
    let exe = std::env::current_exe().ok();
    // A privileged launcher must come from the actual executable's release,
    // before a caller-controlled argv[0] or a development tokens folder.
    for program in [exe, argv0].into_iter().flatten() {
        if let Some(root) = program.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let file = root.join("scripts").join(name);
            if file.is_file() { return Ok(file); }
        }
    }
    let file = tokens.parent().and_then(|p| p.parent()).ok_or("cannot locate test launcher")?.join("scripts").join(name);
    if file.is_file() { Ok(file) } else { Err(format!("Не найден {}", file.display())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_nested_test_compositors_are_redirected() {
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(command(&argv(&["/build/nova-comp", "--stand", "feature"])));
        assert!(command(&argv(&["/build/nova-comp", "--agent-desk"])));
        assert!(!command(&argv(&["/build/nova-comp", "--backend", "headless"])));
        assert!(!command(&argv(&["editor", "--stand"])));
        assert!(app("nova-stand-feature"));
        assert!(app("nova-agent-desk"));
        assert!(!app("nova-editor"));
    }
}
