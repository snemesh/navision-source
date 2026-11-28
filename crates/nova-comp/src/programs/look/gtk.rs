// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GTK 3 and GTK 4 apps in NovaOS's look: a theme of NovaOS's
//! (`nova_gtk`) in the user's themes folder under a name of its own, that
//! name and the colour scheme told to GTK through the desktop's interface
//! settings (running GTK apps load the new theme at once), and libadwaita's
//! colours in the user's `gtk-4.0/gtk.css` (libadwaita apps ignore themes;
//! they switch light and dark at once, a new accent reaches them when they
//! start again). Files that are not NovaOS's are left alone.

use super::{Look, Toolkit};
use nova_gtk::{libadwaita_css, theme_css, theme_name, MARK, PREFIX};
use nova_theme::{Color, Mode};
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

/// The desktop's interface settings (`org.gnome.desktop.interface`), which
/// GTK and the settings portal read.
pub trait InterfaceSettings: Send + Sync {
    fn set(&self, key: &str, value: &str) -> io::Result<()>;
    /// Back to the desktop's default.
    fn reset(&self, key: &str) -> io::Result<()>;
}

/// Through the `gsettings` program.
struct GSettings;

impl InterfaceSettings for GSettings {
    fn set(&self, key: &str, value: &str) -> io::Result<()> {
        gsettings(&["set", "org.gnome.desktop.interface", key, value])
    }

    fn reset(&self, key: &str) -> io::Result<()> {
        gsettings(&["reset", "org.gnome.desktop.interface", key])
    }
}

pub(super) fn gsettings(args: &[&str]) -> io::Result<()> {
    let status = Command::new("gsettings").args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("gsettings {}: {status}", args.join(" "))))
    }
}

/// The size GTK and Chromium give their UI text, in points: 11 pt is the
/// kit's 15 px body at 96 dpi, and GNOME's own default.
const FONT_POINTS: u32 = 11;

pub struct Gtk {
    /// `$XDG_DATA_HOME`: themes go to its `themes`.
    data: PathBuf,
    /// `$XDG_CONFIG_HOME`: libadwaita reads its `gtk-4.0/gtk.css`.
    config: PathBuf,
    settings: Box<dyn InterfaceSettings>,
}

impl Gtk {
    /// The session's user's folders and settings.
    pub fn of_session() -> Self {
        Self { data: nova_paths::xdg::data_home(), config: nova_paths::xdg::config_home(), settings: Box::new(GSettings) }
    }

    fn themes(&self) -> PathBuf {
        self.data.join("themes")
    }

    fn libadwaita(&self) -> PathBuf {
        self.config.join("gtk-4.0/gtk.css")
    }

    /// NovaOS's themes in the themes folder but `keep`.
    fn forget_themes(&self, keep: Option<&str>) -> io::Result<()> {
        let Ok(entries) = std::fs::read_dir(self.themes()) else { return Ok(()) };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(PREFIX) && Some(name.as_str()) != keep && ours(&entry.path().join("gtk-3.0/gtk.css")) {
                std::fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }
}

impl Toolkit for Gtk {
    fn apply(&self, look: &Look) -> io::Result<()> {
        let name = theme_name(look.mode, &look.accent);
        let dir = self.themes().join(&name);
        write(&dir.join("gtk-3.0/gtk.css"), &theme_css(&look.theme, look.mode, nova_gtk::Gtk::Three))?;
        write(&dir.join("gtk-4.0/gtk.css"), &theme_css(&look.theme, look.mode, nova_gtk::Gtk::Four))?;
        write(&dir.join("index.theme"), &format!("[Desktop Entry]\nType=X-GNOME-Metatheme\nName={name}\nComment=NovaOS's look, written by NovaOS\n\n[X-GNOME-Metatheme]\nGtkTheme={name}\n"))?;
        let adw = self.libadwaita();
        if !adw.exists() || ours(&adw) {
            write(&adw, &libadwaita_css(&look.theme))?;
        }
        let scheme = if look.mode == Mode::Dark { "prefer-dark" } else { "prefer-light" };
        self.settings.set("color-scheme", scheme)?;
        self.settings.set("accent-color", nearest_accent(look.theme.accent.chosen[1]))?;
        // Chromium's `system-ui` and GTK's text: the kit's faces.
        self.settings.set("font-name", &format!("{} {FONT_POINTS}", look.theme.fonts.ui))?;
        self.settings.set("monospace-font-name", &format!("{} {FONT_POINTS}", look.theme.fonts.mono))?;
        // Last: the theme is all there when apps load it by its name.
        self.settings.set("gtk-theme", &name)?;
        self.forget_themes(Some(&name))
    }

    fn clear(&self) -> io::Result<()> {
        self.settings.set("gtk-theme", "Adwaita")?;
        self.settings.set("color-scheme", "default")?;
        self.settings.reset("font-name")?;
        self.settings.reset("monospace-font-name")?;
        let adw = self.libadwaita();
        if ours(&adw) {
            std::fs::remove_file(adw)?;
        }
        self.forget_themes(None)
    }
}

/// The file starts with NovaOS's mark.
fn ours(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|s| s.lines().next() == Some(MARK))
}

/// Write a whole file at once: GTK never reads half of one.
fn write(path: &Path, text: &str) -> io::Result<()> {
    nova_paths::file::write_atomic(path, text.as_bytes())
}

/// The accent of GNOME's settings nearest to `c`, for programs that read
/// only that (libadwaita's own, Qt's GNOME platform theme).
fn nearest_accent(c: Color) -> &'static str {
    const ACCENTS: [(&str, u32); 9] = [
        ("blue", 0x3584e4),
        ("teal", 0x2190a4),
        ("green", 0x3a944a),
        ("yellow", 0xc88800),
        ("orange", 0xed5b00),
        ("red", 0xe62d42),
        ("pink", 0xd56199),
        ("purple", 0x9141ac),
        ("slate", 0x6f8396),
    ];
    let dist = |o: Color| (o.r - c.r).powi(2) + (o.g - c.g).powi(2) + (o.b - c.b).powi(2);
    ACCENTS.iter().min_by(|a, b| dist(Color::hex(a.1)).total_cmp(&dist(Color::hex(b.1)))).map_or("blue", |a| a.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Theme;
    use std::sync::{Arc, Mutex};

    #[derive(Default, Clone)]
    struct Recorded(Arc<Mutex<Vec<(String, String)>>>);

    impl InterfaceSettings for Recorded {
        fn set(&self, key: &str, value: &str) -> io::Result<()> {
            self.0.lock().unwrap().push((key.into(), value.into()));
            Ok(())
        }
        fn reset(&self, key: &str) -> io::Result<()> {
            self.set(key, "<default>")
        }
    }

    impl Recorded {
        fn last(&self, key: &str) -> Option<String> {
            self.0.lock().unwrap().iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        }
    }

    fn gtk(root: &Path) -> (Gtk, Recorded) {
        let rec = Recorded::default();
        (Gtk { data: root.join("data"), config: root.join("config"), settings: Box::new(rec.clone()) }, rec)
    }

    fn look(mode: Mode, accent: &str) -> Look {
        let base = Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        let look = nova_theme::Appearance { accent: accent.into(), ..Default::default() };
        Look { theme: base.styled(&look), mode, accent: accent.into() }
    }

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-app-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_look_is_a_theme_of_its_own_and_the_settings_name_it() {
        let dir = root("apply");
        let (g, rec) = gtk(&dir);
        g.apply(&look(Mode::Light, "violet")).unwrap();
        let theme = dir.join("data/themes/NovaOS-light-violet");
        assert!(ours(&theme.join("gtk-3.0/gtk.css")) && ours(&theme.join("gtk-4.0/gtk.css")));
        assert!(ours(&dir.join("config/gtk-4.0/gtk.css")), "libadwaita's colours");
        assert_eq!(rec.last("gtk-theme").as_deref(), Some("NovaOS-light-violet"));
        assert_eq!(rec.last("color-scheme").as_deref(), Some("prefer-light"));
        assert_eq!(rec.last("accent-color").as_deref(), Some("purple"));
        assert_eq!(rec.last("font-name").as_deref(), Some("Inter 11"));
        assert_eq!(rec.last("monospace-font-name").as_deref(), Some("JetBrains Mono 11"));
        assert_eq!(rec.0.lock().unwrap().last().map(|(k, _)| k.as_str()), Some("gtk-theme"), "the name comes last");

        g.apply(&look(Mode::Dark, "violet")).unwrap();
        assert!(!theme.exists(), "the theme before is gone");
        assert!(dir.join("data/themes/NovaOS-dark-violet/gtk-3.0/gtk.css").exists());
        assert_eq!(rec.last("color-scheme").as_deref(), Some("prefer-dark"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_users_own_files_and_themes_are_left_alone() {
        let dir = root("own");
        let (g, rec) = gtk(&dir);
        let own_css = dir.join("config/gtk-4.0/gtk.css");
        write(&own_css, "/* mine */\nwindow { color: red; }\n").unwrap();
        let own_theme = dir.join("data/themes/NovaOS-light-mine/gtk-3.0/gtk.css");
        write(&own_theme, "/* a theme of the user's own that happens to share the prefix */").unwrap();
        g.apply(&look(Mode::Light, "rose")).unwrap();
        g.clear().unwrap();
        assert_eq!(std::fs::read_to_string(&own_css).unwrap(), "/* mine */\nwindow { color: red; }\n");
        assert!(own_theme.exists());
        assert!(!dir.join("data/themes/NovaOS-light-rose").exists(), "NovaOS's own theme is gone");
        assert_eq!(rec.last("gtk-theme").as_deref(), Some("Adwaita"));
        assert_eq!(rec.last("color-scheme").as_deref(), Some("default"));
        assert_eq!(rec.last("font-name").as_deref(), Some("<default>"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn accents_go_to_gnomes_nearest() {
        assert_eq!(nearest_accent(Color::hex(0x4B5DDF)), "blue");
        assert_eq!(nearest_accent(Color::hex(0x7A4AE6)), "purple");
        assert_eq!(nearest_accent(Color::hex(0xE3578E)), "pink");
    }
}
