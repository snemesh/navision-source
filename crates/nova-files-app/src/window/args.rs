// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a launch asks of the window: the view, and the place to show.

use nova_files::View;

/// The view a launch asks for: `icons`, `list`, `cols` or `dual`, comma
/// separated with `max` (the compositor's `--files` value).
pub fn view_arg(value: &str) -> (Option<View>, bool) {
    let mut view = None;
    let mut max = false;
    for part in value.split(',') {
        match part {
            "icons" => view = Some(View::Icons),
            "list" => view = Some(View::List),
            "cols" | "columns" => view = Some(View::Columns),
            "dual" => view = Some(View::Dual),
            "max" => max = true,
            _ => {}
        }
    }
    (view, max)
}

/// `--view VALUE` among `args`.
pub fn view_of(args: &[String]) -> (Option<View>, bool) {
    args.iter().position(|a| a == "--view").and_then(|i| args.get(i + 1)).map_or((None, false), |v| view_arg(v))
}

/// The place `args` name ([`crate::open`]): `--folder PATH` (System
/// Brain's `open_folder` asks for one through the compositor), or a path or
/// `file://` address as other programs start a file manager. A file is
/// shown selected in its folder ("Show in folder", `nova-portal`).
pub fn folder_of(args: &[String]) -> Option<std::path::PathBuf> {
    crate::open::folder(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launches_name_their_view() {
        assert_eq!(view_arg("list"), (Some(View::List), false));
        assert_eq!(view_arg("cols,max"), (Some(View::Columns), true));
        assert_eq!(view_arg("max"), (None, true));
        assert_eq!(view_of(&["--view".into(), "dual".into()]), (Some(View::Dual), false));
        assert_eq!(view_of(&[]), (None, false));
    }
}
