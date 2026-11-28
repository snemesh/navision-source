// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl scanout FILE`: what a test monitor shows, read back from the
//! display once it composed its planes ([`nova_ipc::Request::Scanout`]) —
//! for the checks that set it beside `screenshot`, the scene drawn again,
//! and those that compare captures with a headless monitor's own frame.

use nova_ipc::Request;

pub const USAGE: &str = "       nova-ctl scanout FILE [--output NAME]
                                            PNG of what a test monitor shows, as its display composed
                                            the planes (nova-comp --drm on vkms, writeback), or a
                                            headless monitor's frame as composed";

pub const COMMANDS: [&str; 1] = ["scanout"];

fn parse(args: &[&str]) -> Result<(String, Option<String>), String> {
    match args {
        [file] if !file.starts_with("--") => Ok((file.to_string(), None)),
        [file, "--output", name] if !file.starts_with("--") => Ok((file.to_string(), Some(name.to_string()))),
        _ => Err(format!("usage: {}", USAGE.trim_start())),
    }
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (file, output) = parse(args)?;
    // The compositor writes the file: a path independent of our directory.
    let path = std::path::absolute(&file).map_err(|e| format!("{file}: {e}"))?;
    let path = path.to_str().ok_or(format!("{}: not a UTF-8 path", path.display()))?.to_string();
    crate::comp::connect()?.screenshot(&Request::Scanout { output, path }).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_and_maybe_an_output() {
        assert_eq!(parse(&["a.png"]), Ok(("a.png".into(), None)));
        assert_eq!(parse(&["a.png", "--output", "Virtual-1"]), Ok(("a.png".into(), Some("Virtual-1".into()))));
        assert!(parse(&[]).is_err());
        assert!(parse(&["--output", "x"]).is_err());
    }
}
