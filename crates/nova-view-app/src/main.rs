// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-view FILE`: «Просмотр», NovaOS's picture viewer, as macOS's
//! Preview shows a picture: fitted to the window, zoomed and moved about,
//! the folder's other pictures one after another, and «Разметка» to mark
//! it up (`nova-shot`). Pictures open here from Files, from a browser's
//! downloads and from `xdg-open` (`nova_launch::open` decides).
//!
//! A Wayland client of its own (`nova-app`): a crash in it never takes the
//! desktop down, and a huge picture is read and scaled off its thread.

mod album;
mod load;
mod pixels;
#[cfg(test)]
mod prints;
mod ui;
mod view;
mod window;

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

const USAGE: &str = "nova-view [FILE | file://URI]";

/// The picture the arguments name: a path or a `file://` address, as
/// `.desktop` files pass them (`%U`). A name need not be UTF-8: one that
/// is not is a path as it is, byte for byte.
fn picture(args: &[OsString]) -> Result<Option<PathBuf>, String> {
    let dashes = args.iter().any(|x| x == "--");
    match args.iter().find(|a| *a != "--") {
        None => Ok(None),
        Some(a) if a.as_encoded_bytes().starts_with(b"-") && !dashes => Err(format!("unknown option {}", a.to_string_lossy())),
        Some(a) => match a.to_str() {
            Some(s) => nova_paths::uri::path_or_uri(s).map(Some).ok_or_else(|| format!("{s}: not a local file")),
            None => Ok(Some(PathBuf::from(a))),
        },
    }
}

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("usage: {USAGE}");
        return ExitCode::SUCCESS;
    }
    let path = match picture(&args) {
        // Its folder is read for the others: a relative path is made whole.
        Ok(path) => path.map(|p| std::path::absolute(&p).unwrap_or(p)),
        Err(err) => {
            eprintln!("{err}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let config = nova_app::Config {
        app_id: "nova-view",
        single_instance: false,
        min_size: (520, 360),
        default_size: (1100, 760),
        maximized: false,
        fixed: false,
        parent: None,
        // The toolbar is the title bar, as in Preview.
        strip: Some(ui::STRIP),
    };
    let args = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let code = nova_app::run(config, args, move |waker, _| Box::new(window::ViewWindow::open(path, waker)));
    ExitCode::from(code.clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_path_or_a_file_address_names_the_picture() {
        assert_eq!(picture(&args(&["/p/a.png"])), Ok(Some(PathBuf::from("/p/a.png"))));
        assert_eq!(picture(&args(&["file:///p/%D0%A4%D0%BE%D1%82%D0%BE.jpg"])), Ok(Some(PathBuf::from("/p/Фото.jpg"))));
        assert_eq!(picture(&args(&["--", "-x.png"])), Ok(Some(PathBuf::from("-x.png"))));
        assert_eq!(picture(&args(&[])), Ok(None));
        assert!(picture(&args(&["--zoom"])).is_err());
        assert!(picture(&args(&["https://example.com/a.png"])).is_err());
    }

    /// A name that is not UTF-8 (CP1251, Latin-1) names the picture byte for byte.
    #[test]
    fn a_name_that_is_not_utf8_is_the_picture_as_it_is() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let name = OsStr::from_bytes(b"/tmp/caf\xe9.png");
        assert_eq!(picture(&[OsString::from("--"), name.to_owned()]), Ok(Some(PathBuf::from(name))));
        assert_eq!(picture(&[name.to_owned()]), Ok(Some(PathBuf::from(name))));
    }
}
