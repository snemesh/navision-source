// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Write NovaOS's GTK look into a folder, for looking at it with real GTK
//! apps (`GTK_THEME=<name> XDG_DATA_HOME=<dir>/data XDG_CONFIG_HOME=<dir>/config app`):
//!
//! ```text
//! cargo run -p nova-gtk --example write_theme -- DIR light|dark [ACCENT]
//! ```
//!
//! It prints the theme's name.

use nova_gtk::{libadwaita_css, theme_css, theme_name, Gtk};
use nova_theme::{Appearance, Mode, Theme};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(dir), Some(mode)) = (args.first(), args.get(1)) else { return Err("usage: write_theme DIR light|dark [ACCENT]".into()) };
    let mode = if mode == "dark" { Mode::Dark } else { Mode::Light };
    let tokens = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json");
    let look = Appearance { accent: args.get(2).cloned().unwrap_or_default(), ..Default::default() };
    let theme = Theme::load(tokens)?.styled(&look);
    let accent = theme.accent_option(&look).id.clone();
    let name = theme_name(mode, &accent);
    let root = Path::new(dir);
    for (gtk, sub) in [(Gtk::Three, "gtk-3.0"), (Gtk::Four, "gtk-4.0")] {
        let at = root.join("data/themes").join(&name).join(sub);
        std::fs::create_dir_all(&at)?;
        std::fs::write(at.join("gtk.css"), theme_css(&theme, mode, gtk))?;
    }
    std::fs::create_dir_all(root.join("config/gtk-4.0"))?;
    std::fs::write(root.join("config/gtk-4.0/gtk.css"), libadwaita_css(&theme))?;
    println!("{name}");
    Ok(())
}
