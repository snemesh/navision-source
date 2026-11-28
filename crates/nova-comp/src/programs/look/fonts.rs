// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Every app's text in NovaOS's faces: a fontconfig file in the user's
//! `fontconfig/conf.d` that puts the theme's UI face first for the generic
//! families (`sans-serif`, `system-ui`) and its mono face for `monospace`,
//! and gives Apple's family names (`-apple-system`, `SF Pro`, `SF Mono`,
//! `Menlo`) the same faces. Electron and Chromium apps, whose pages ask for
//! Apple's faces and fall through to `sans-serif`, then get Inter instead of
//! DejaVu Sans; so do Qt, Firefox and anything else on fontconfig. Apps read
//! it when they start. A file without NovaOS's mark is the user's and is
//! left alone.

use super::{Look, Toolkit};
use std::{io, path::PathBuf};

/// The first line of the file: NovaOS's, rewritten with every look.
const MARK: &str = "<!-- NovaOS writes this file from its theme; change this line to keep your own. -->";

/// Names apps ask for that mean "the system's UI face".
const UI: [&str; 8] = ["sans-serif", "system-ui", "ui-sans-serif", "-apple-system", "BlinkMacSystemFont", "SF Pro", "SF Pro Text", "SF Pro Display"];
/// Names that mean "the system's monospace face".
const MONO: [&str; 6] = ["monospace", "ui-monospace", "SF Mono", "SFMono-Regular", "Menlo", "Monaco"];

pub struct Fontconfig {
    /// `$XDG_CONFIG_HOME`: fontconfig reads its `fontconfig/conf.d`.
    config: PathBuf,
}

impl Fontconfig {
    /// The session's user's folder.
    pub fn of_session() -> Self {
        Self { config: nova_paths::xdg::config_home() }
    }

    fn file(&self) -> PathBuf {
        self.config.join("fontconfig/conf.d/60-novaos.conf")
    }
}

impl Toolkit for Fontconfig {
    fn apply(&self, look: &Look) -> io::Result<()> {
        let file = self.file();
        if file.exists() && !ours(&file) {
            return Ok(());
        }
        nova_paths::file::write_atomic(&file, conf(&look.theme.fonts.ui, &look.theme.fonts.mono).as_bytes())
    }

    fn clear(&self) -> io::Result<()> {
        let file = self.file();
        if ours(&file) {
            std::fs::remove_file(file)?;
        }
        Ok(())
    }
}

/// The file starts with NovaOS's mark.
fn ours(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|s| s.lines().next() == Some(MARK))
}

/// The fontconfig file for these faces.
fn conf(ui: &str, mono: &str) -> String {
    let mut out = format!("{MARK}\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n");
    for (names, face) in [(&UI[..], ui), (&MONO[..], mono)] {
        for name in names {
            // `same`: the face as strong as the name asked for, so it wins
            // over the system's own preferences for the generic families.
            out += &format!("  <alias binding=\"same\"><family>{}</family><prefer><family>{}</family></prefer></alias>\n", escape(name), escape(face));
        }
    }
    out + "</fontconfig>\n"
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::{Mode, Theme};

    fn look() -> Look {
        let theme = Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Light, accent: "violet".into() }
    }

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-app-fonts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_generic_and_apples_names_get_the_themes_faces() {
        let text = conf("Inter", "JetBrains Mono");
        assert!(text.starts_with(MARK));
        for name in ["sans-serif", "system-ui", "-apple-system"] {
            assert!(text.contains(&format!("<family>{name}</family><prefer><family>Inter</family>")), "{name}");
        }
        for name in ["monospace", "SF Mono"] {
            assert!(text.contains(&format!("<family>{name}</family><prefer><family>JetBrains Mono</family>")), "{name}");
        }
        assert!(conf("A&B", "M").contains("<family>A&amp;B</family>"));
    }

    #[test]
    fn written_with_a_look_and_gone_with_the_switch() {
        let dir = root("apply");
        let f = Fontconfig { config: dir.clone() };
        f.apply(&look()).unwrap();
        let text = std::fs::read_to_string(f.file()).unwrap();
        assert!(text.contains("<family>Inter</family>"), "the tokens' UI face");
        f.clear().unwrap();
        assert!(!f.file().exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_users_own_file_is_left_alone() {
        let dir = root("own");
        let f = Fontconfig { config: dir.clone() };
        nova_paths::file::write_atomic(&f.file(), b"<fontconfig/>\n").unwrap();
        f.apply(&look()).unwrap();
        f.clear().unwrap();
        assert_eq!(std::fs::read_to_string(f.file()).unwrap(), "<fontconfig/>\n");
        let _ = std::fs::remove_dir_all(dir);
    }
}
