// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Терминал: the font, size, cursor and line spacing of NovaOS
//! terminals. The choices live in `settings.json` (`terminal`) and are
//! written for foot as `$XDG_CONFIG_HOME/nova/terminal.ini`, which
//! `scripts/nova-term` includes after NovaOS's `session/foot.ini` and the
//! user's own `foot.ini`: what is chosen here wins, what is not chosen is
//! left to them. Only new windows read it (foot cannot reload).
//!
//! «Печать по буквам» (`typing`, `typing_speed`) is not foot's: every
//! terminal session reads it from `settings.json` itself
//! (`nova_keep::typing`), open ones as soon as the file is saved.
//!
//! The fonts offered are the monospace ones installed, found by `fc-list`
//! on a thread of its own the first time the section is shown ([`Fonts`]).

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_settings::TerminalModel;
use nova_shell_ui::{TermChoice, TERM_SIZES};
use serde::{Deserialize, Serialize};
use smithay::reexports::calloop::channel;
use std::path::PathBuf;

/// NovaOS's own terminal font and size (`session/foot.ini`).
pub const NOVA_FONT: &str = "JetBrains Mono";
const NOVA_SIZE: f32 = 9.5;
/// foot's `[cursor] style` per shape of Settings.
const CURSORS: [&str; 3] = ["beam", "block", "underline"];
/// Line height per spacing, as a share of the font size; NovaOS's own
/// (15 pt lines for 9.5 pt) is «Обычно».
const SPACINGS: [f32; 3] = [1.3, 1.58, 1.85];

/// What the user chose; `None`: not chosen, NovaOS's or their foot.ini's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TermLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// Index into the cursor shapes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<usize>,
    /// Index into the spacings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blink: Option<bool>,
    /// «Печать по буквам»; the names are `nova_keep::typing`'s.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typing: Option<bool>,
    /// Index into `nova_keep::typing::SPEEDS`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typing_speed: Option<usize>,
}

impl TermLook {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Take a segment's choice; `fonts` are the ones offered.
    pub fn choose(&mut self, choice: TermChoice, i: usize, fonts: &[String]) {
        match choice {
            TermChoice::Font => {
                if let Some(f) = fonts.get(i) {
                    self.font = Some(f.clone());
                }
            }
            TermChoice::Size => self.size = Some(TERM_SIZES[i.min(TERM_SIZES.len() - 1)]),
            TermChoice::Cursor => self.cursor = Some(i.min(CURSORS.len() - 1)),
            TermChoice::Spacing => self.spacing = Some(i.min(SPACINGS.len() - 1)),
            TermChoice::TypingSpeed => self.typing_speed = Some(i.min(nova_keep::typing::SPEEDS.len() - 1)),
        }
    }

    pub fn toggle_blink(&mut self) {
        self.blink = Some(!self.blink.unwrap_or(true));
    }

    /// «Печать по буквам» on or off; off is NovaOS's own.
    pub fn toggle_typing(&mut self) {
        self.typing = Some(!self.typing.unwrap_or(false));
    }

    /// The section's view: what is in use, NovaOS's own where nothing was chosen.
    pub fn model(&self, fonts: &[String]) -> TerminalModel {
        let font = self.font.as_deref().unwrap_or(NOVA_FONT);
        let size = self.size.unwrap_or(NOVA_SIZE);
        TerminalModel {
            fonts: fonts.to_vec(),
            font: fonts.iter().position(|f| f == font).unwrap_or(0),
            size: TERM_SIZES.iter().position(|s| (s - size).abs() < 0.01).unwrap_or(0),
            cursor: self.cursor.unwrap_or(0),
            spacing: self.spacing.unwrap_or(1),
            blink: self.blink.unwrap_or(true),
            typing: self.typing.unwrap_or(false),
            typing_speed: self.typing_speed.unwrap_or(nova_keep::typing::DEFAULT_SPEED),
        }
    }

    /// The choices in foot's format: only what was chosen. A line height
    /// follows the size (and is written with the size or the spacing).
    pub fn ini(&self) -> String {
        let mut main = Vec::new();
        if self.font.is_some() || self.size.is_some() {
            let font = self.font.as_deref().unwrap_or(NOVA_FONT);
            let size = self.size.unwrap_or(NOVA_SIZE);
            main.push(format!("font={font}:size={size}"));
            for (key, weight) in [("font-bold", "bold"), ("font-italic", "regular:slant=italic"), ("font-bold-italic", "bold:slant=italic")] {
                main.push(format!("{key}={font}:weight={weight}:size={size}"));
            }
        }
        if self.size.is_some() || self.spacing.is_some() {
            let size = self.size.unwrap_or(NOVA_SIZE);
            let ratio = SPACINGS[self.spacing.unwrap_or(1).min(SPACINGS.len() - 1)];
            main.push(format!("line-height={}", (size * ratio * 2.0).round() / 2.0));
        }
        let mut cursor = Vec::new();
        if let Some(i) = self.cursor {
            cursor.push(format!("style={}", CURSORS[i.min(CURSORS.len() - 1)]));
        }
        if let Some(blink) = self.blink {
            cursor.push(format!("blink={}", if blink { "yes" } else { "no" }));
        }
        let mut out = String::from("# Written by NovaOS from Settings → Терминал; changes here are lost.\n# Your own settings: foot.ini next to this file.\n");
        for (name, lines) in [("main", main), ("cursor", cursor)] {
            if !lines.is_empty() {
                out.push_str(&format!("\n[{name}]\n{}\n", lines.join("\n")));
            }
        }
        out
    }

    /// `$XDG_CONFIG_HOME/nova/terminal.ini`.
    pub fn path() -> PathBuf {
        crate::settings::Settings::path().with_file_name("terminal.ini")
    }

    /// Write [`Self::ini`] for new terminal windows, off the main thread.
    pub fn save(&self) {
        crate::fs::disk::write(Self::path(), self.ini().into_bytes(), "terminal settings");
    }
}

/// The monospace fonts installed, looked up once.
#[derive(Debug, Default)]
pub enum Fonts {
    #[default]
    NotAsked,
    Looking,
    Found(Vec<String>),
}

impl Fonts {
    pub fn list(&self) -> &[String] {
        match self {
            Fonts::Found(fonts) => fonts,
            _ => &[],
        }
    }
}

/// Families in `fc-list : family spacing` output that are monospace,
/// NovaOS's own first, the rest by name. A line is "Family[,Style name]:spacing=N";
/// 100 is mono, 90 dual width (fonts such as Noto Sans Mono CJK). Colour
/// emoji call themselves mono too (every glyph one width): no letters, not listed.
pub fn mono_families(fc_list: &str) -> Vec<String> {
    let mut families: Vec<String> = fc_list
        .lines()
        .filter_map(|line| {
            let (names, spacing) = line.rsplit_once(":spacing=")?;
            (spacing.trim() == "100").then(|| names.split(',').next().unwrap_or("").trim().replace('\\', ""))
        })
        .filter(|f| !f.is_empty() && !f.contains("Emoji"))
        .collect();
    families.sort_by_key(|f| (f != NOVA_FONT, f.to_lowercase()));
    families.dedup();
    families
}

/// Run `fc-list` (it reads every font's file: seconds on a cold disk).
pub fn look_up() -> Vec<String> {
    let out = std::process::Command::new("fc-list").args([":", "family", "spacing"]).stderr(std::process::Stdio::null()).output();
    let found = out.ok().filter(|o| o.status.success()).map(|o| mono_families(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
    if found.is_empty() { vec![NOVA_FONT.to_string()] } else { found }
}

impl NovaState {
    /// Settings may show Терминал now: look the fonts up, the first time.
    pub fn terminal_fonts_wanted(&mut self) {
        // Терминал lists them, and so does the Помощник's «Внешний вид» for its code.
        let shown = [nova_shell_ui::SectionId::Terminal, nova_shell_ui::SectionId::AssistantLook].into_iter().any(|s| self.settings_shows(s));
        if !shown || !matches!(self.shell.term_fonts(), Fonts::NotAsked) {
            return;
        }
        *self.shell.term_fonts_mut() = Fonts::Looking;
        let (tx, rx) = channel::channel::<Vec<String>>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(fonts) = event {
                *state.shell.term_fonts_mut() = Fonts::Found(fonts);
                state.frame.redraw(Redraw::Look);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot wait for the font list");
            *self.shell.term_fonts_mut() = Fonts::Found(vec![NOVA_FONT.to_string()]);
            return;
        }
        let spawned = nova_panic::spawn("nova-fonts", move || {
            let _ = tx.send(look_up());
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot look the fonts up");
        }
    }

    /// A segment of Settings → Терминал.
    pub fn set_terminal(&mut self, choice: TermChoice, i: usize) {
        self.settings.terminal_mut().choose(choice, i, self.shell.term_fonts().list());
        self.terminal_changed();
    }

    pub fn toggle_terminal_blink(&mut self) {
        self.settings.terminal_mut().toggle_blink();
        self.terminal_changed();
    }

    /// The terminal sessions hear it from `settings.json` once it is saved.
    pub fn toggle_terminal_typing(&mut self) {
        self.settings.terminal_mut().toggle_typing();
        self.terminal_changed();
    }

    fn terminal_changed(&mut self) {
        tracing::info!(look = ?self.settings.terminal(), "terminal look changed");
        self.settings.save();
        self.settings.terminal().save();
        self.frame.redraw(Redraw::Look);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_chosen_writes_nothing_but_the_header() {
        let ini = TermLook::default().ini();
        assert!(!ini.contains('['), "{ini}");
    }

    #[test]
    fn a_size_brings_its_font_and_line_height() {
        let look = TermLook { size: Some(12.0), ..Default::default() };
        let ini = look.ini();
        assert!(ini.contains("[main]\nfont=JetBrains Mono:size=12\n"), "{ini}");
        assert!(ini.contains("font-bold=JetBrains Mono:weight=bold:size=12"));
        assert!(ini.contains("line-height=19"), "12 × 1.58 to half points: {ini}");
        assert!(!ini.contains("[cursor]"));
    }

    #[test]
    fn spacing_and_cursor_alone() {
        let look = TermLook { spacing: Some(0), cursor: Some(1), blink: Some(false), ..Default::default() };
        let ini = look.ini();
        assert!(!ini.contains("font="), "{ini}");
        assert!(ini.contains("line-height=12.5"), "9.5 × 1.3: {ini}");
        assert!(ini.contains("[cursor]\nstyle=block\nblink=no\n"));
    }

    #[test]
    fn choices_and_the_view_agree() {
        let fonts = vec!["JetBrains Mono".to_string(), "DejaVu Sans Mono".to_string()];
        let mut look = TermLook::default();
        let v = look.model(&fonts);
        assert_eq!((v.font, v.size, v.cursor, v.spacing, v.blink), (0, 0, 0, 1, true), "NovaOS's own");
        look.choose(TermChoice::Font, 1, &fonts);
        look.choose(TermChoice::Size, 3, &fonts);
        look.choose(TermChoice::Spacing, 9, &fonts);
        look.toggle_blink();
        let v = look.model(&fonts);
        assert_eq!((v.font, v.size, v.spacing, v.blink), (1, 3, 2, false));
        assert_eq!(look.font.as_deref(), Some("DejaVu Sans Mono"));
        look.choose(TermChoice::Font, 7, &fonts);
        assert_eq!(look.font.as_deref(), Some("DejaVu Sans Mono"), "a font not offered changes nothing");
    }

    #[test]
    fn settings_json_keeps_only_what_was_chosen() {
        let look = TermLook { size: Some(11.0), ..Default::default() };
        assert_eq!(serde_json::to_string(&look).unwrap(), r#"{"size":11.0}"#);
        assert_eq!(serde_json::from_str::<TermLook>("{}").unwrap(), TermLook::default());
    }

    #[test]
    fn the_terminal_sessions_read_typing_as_it_is_saved() {
        let typing = |look: &TermLook| nova_keep::typing::from_settings(format!(r#"{{"terminal":{}}}"#, serde_json::to_string(look).unwrap()).as_bytes());
        let mut look = TermLook::default();
        assert_eq!(typing(&look), None, "off unless chosen");
        assert!(!look.model(&[]).typing);
        look.toggle_typing();
        assert_eq!(typing(&look), Some(nova_keep::typing::SPEEDS[nova_keep::typing::DEFAULT_SPEED]));
        look.choose(TermChoice::TypingSpeed, 0, &[]);
        assert_eq!(typing(&look), Some(nova_keep::typing::SPEEDS[0]));
        assert_eq!((look.model(&[]).typing, look.model(&[]).typing_speed), (true, 0));
        look.toggle_typing();
        assert_eq!(typing(&look), None);
        assert_eq!(nova_shell_ui::settings::TERM_TYPING_SPEEDS, nova_keep::typing::SPEED_NAMES, "Settings names the speeds the sessions have");
    }

    #[test]
    fn mono_families_from_fc_list() {
        let out = "DejaVu Sans:spacing=0\nLiberation Mono:spacing=100\nJetBrains Mono,JetBrains Mono Light:spacing=100\nJetBrains Mono:spacing=100\nNoto Sans Mono CJK SC:spacing=90\nDejaVu Sans Mono:spacing=100\nUbuntu\\-Mono:spacing=100\nNoto Color Emoji:spacing=100\nbroken line\n";
        assert_eq!(mono_families(out), ["JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono", "Ubuntu-Mono"]);
    }
}
