// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The icon file of an `Icon=` value: a path as is, else the largest one
//! in the icon themes of the data folders, else `/usr/share/pixmaps`.

use std::path::{Path, PathBuf};

/// Icon file for an `Icon=` value: a path as is, else the largest one in
/// the hicolor (or Ubuntu's) theme, else `/usr/share/pixmaps`.
pub fn find_icon(icon: &str, icon_dirs: &[PathBuf]) -> Option<PathBuf> {
    let p = Path::new(icon);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_owned());
    }
    const SIZES: &[&str] = &["scalable", "512x512", "256x256", "192x192", "128x128", "96x96", "64x64", "48x48", "32x32"];
    for theme in ["hicolor", "Yaru", "Adwaita"] {
        for size in SIZES {
            for dir in icon_dirs {
                for ext in ["svg", "png"] {
                    let f = dir.join(theme).join(size).join("apps").join(format!("{icon}.{ext}"));
                    if f.is_file() {
                        return Some(f);
                    }
                }
            }
        }
    }
    ["svg", "png"].iter().map(|ext| PathBuf::from(format!("/usr/share/pixmaps/{icon}.{ext}"))).find(|f| f.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_icon_of_a_theme_wins() {
        let dir = std::env::temp_dir().join(format!("nova-icons-{}", std::process::id()));
        for size in ["48x48", "256x256"] {
            let apps = dir.join("hicolor").join(size).join("apps");
            std::fs::create_dir_all(&apps).unwrap();
            std::fs::write(apps.join("nova-test-app.png"), b"png").unwrap();
        }
        let found = find_icon("nova-test-app", std::slice::from_ref(&dir));
        assert_eq!(found, Some(dir.join("hicolor/256x256/apps/nova-test-app.png")));
        assert!(find_icon(&dir.join("hicolor/48x48/apps/nova-test-app.png").to_string_lossy(), &[]).is_some(), "a path as is");
        assert_eq!(find_icon("nova-no-such-icon", std::slice::from_ref(&dir)), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
